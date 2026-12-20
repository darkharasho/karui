//! `net`'s servers and client sockets (`js/node/net.js` is the rest): TCP, and local sockets that
//! are Unix sockets on POSIX and named pipes (`\\.\pipe\name`) on Windows. Connected sockets are
//! `io.rs` streams, read and written with `ioRead`, `ioWrite`, `ioShutdown` and `ioClose`.
//!
//! Ops:
//! - `netListen({ kind: 'tcp'|'ipc', host, port, path })` listens and returns `{ rid, address }`,
//!   `address` being `{ address, family, port }` for TCP and the path for a local socket. TCP with
//!   no host listens on `::` (also taking IPv4) or, without IPv6, on `0.0.0.0`, as Node does. The
//!   server holds a liveness handle, ref'd until `netRef(rid, false)`, released by `netClose`;
//! - `netAccept(rid)` resolves to the next connection, `{ rid, remoteAddress, remotePort,
//!   remoteFamily }` (only `rid` for a local socket), or `null` once the server is closed. It is
//!   weak: the server's handle is what keeps the process alive;
//! - `netClose(rid)` stops listening (a Unix socket's file is removed, as libuv does);
//! - `netRef(rid, refed)` refs or unrefs the server;
//! - `netConnect({ kind, host, port, path })` connects and resolves to `{ rid, remoteAddress,
//!   remotePort, remoteFamily, localAddress, localPort }` (only `rid` for a local socket).
//!   Failures carry the address tried for Node's `connect ECONNREFUSED 127.0.0.1:80`.
//!
//! The errors of `netListen` and `netConnect` carry the address in `path` and the port (as a
//! string) in `dest`; `net.js` makes them the error's `address` and `port`.

use std::cell::{Cell, RefCell};
use std::future::{poll_fn, Future};
use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, ToSocketAddrs};
use std::pin::pin;
use std::rc::Rc;
use std::task::Poll;
use std::time::Duration;

use tokio::sync::Notify;

use super::io::IoResource;
use super::{HandleId, LocalBoxFuture, OpError, OpRegistry, OpState, OpValue};

pub(super) fn register(registry: &mut OpRegistry) {
    registry.sync("netListen", net_listen);
    registry.async_op_weak("netAccept", net_accept);
    registry.sync("netClose", net_close);
    registry.sync("netRef", net_ref);
    registry.async_op("netConnect", net_connect);
}

/// libuv's default backlog, as Node passes it.
const BACKLOG: i32 = 511;

fn invalid(message: impl Into<String>) -> OpError {
    OpError::with_code("ERR_INVALID_ARG_VALUE", message)
}

/// What `netListen` and `netConnect` are given.
pub(super) struct Target {
    ipc: bool,
    pub(super) host: Option<String>,
    pub(super) port: u16,
    path: String,
}

pub(super) fn parse_target(args: &[OpValue]) -> Result<Target, OpError> {
    let Some(OpValue::Object(fields)) = args.first() else {
        return Err(invalid("expected an options object"));
    };
    let mut target = Target {
        ipc: false,
        host: None,
        port: 0,
        path: String::new(),
    };
    for (key, value) in fields {
        match (key.as_str(), value) {
            ("kind", OpValue::String(k)) => target.ipc = k == "ipc",
            ("host", OpValue::String(h)) => target.host = Some(h.clone()),
            ("host", OpValue::Undefined | OpValue::Null) => {}
            ("port", OpValue::Number(n)) if (0.0..65536.0).contains(n) && n.fract() == 0.0 => {
                target.port = *n as u16
            }
            ("port", OpValue::Undefined) => {}
            ("path", OpValue::String(p)) => target.path = p.clone(),
            ("path", OpValue::Undefined) => {}
            (key, _) => return Err(invalid(format!("bad option {key:?}"))),
        }
    }
    Ok(target)
}

fn number(n: impl Into<f64>) -> OpValue {
    OpValue::Number(n.into())
}

fn family(addr: &SocketAddr) -> &'static str {
    if addr.is_ipv4() {
        "IPv4"
    } else {
        "IPv6"
    }
}

/// `addr` as Node's `AddressInfo`.
pub(super) fn address_info(addr: &SocketAddr) -> OpValue {
    OpValue::Object(vec![
        ("address".into(), OpValue::String(addr.ip().to_string())),
        ("family".into(), OpValue::String(family(addr).into())),
        ("port".into(), number(addr.port())),
    ])
}

/// A system error with the address it was about, as Node's `exceptionWithHostPort`.
fn with_address(err: &io::Error, syscall: &str, address: String, port: Option<u16>) -> OpError {
    let mut error = OpError::from_io(err, syscall, None);
    // `path` carries the address and `dest` the port; net.js names them `address` and `port`.
    error.path = Some(address);
    error.dest = port.map(|p| p.to_string());
    error
}

fn resolve_error(host: &str) -> OpError {
    let mut error = OpError::sys("ENOTFOUND", "getaddrinfo");
    error.path = Some(host.to_owned());
    error
}

/// A TCP listener as libuv makes one: on `::` with IPv4 too, or `0.0.0.0` without IPv6, when
/// there is no host; `SO_REUSEADDR` on POSIX.
pub(super) fn bind_tcp(target: &Target) -> Result<tokio::net::TcpListener, OpError> {
    use socket2::{Domain, Protocol, Socket, Type};
    let any = target.host.is_none();
    let addr = match &target.host {
        None => SocketAddr::new(IpAddr::V6(Ipv6Addr::UNSPECIFIED), target.port),
        Some(host) => match host.parse::<IpAddr>() {
            Ok(ip) => SocketAddr::new(ip, target.port),
            Err(_) => (host.as_str(), target.port)
                .to_socket_addrs()
                .ok()
                .and_then(|mut addrs| addrs.next())
                .ok_or_else(|| resolve_error(host))?,
        },
    };
    let fail = |e: &io::Error, addr: &SocketAddr| {
        with_address(e, "listen", addr.ip().to_string(), Some(addr.port()))
    };
    let make = |addr: &SocketAddr| -> io::Result<Socket> {
        let socket = Socket::new(
            Domain::for_address(*addr),
            Type::STREAM,
            Some(Protocol::TCP),
        )?;
        if addr.is_ipv6() && any {
            socket.set_only_v6(false)?;
        }
        #[cfg(unix)]
        socket.set_reuse_address(true)?;
        Ok(socket)
    };
    let (socket, addr) = match make(&addr) {
        Ok(socket) => (socket, addr),
        // No IPv6 on this machine.
        Err(_) if any => {
            let v4 = SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), target.port);
            (make(&v4).map_err(|e| fail(&e, &v4))?, v4)
        }
        Err(e) => return Err(fail(&e, &addr)),
    };
    socket
        .bind(&addr.into())
        .and_then(|()| socket.listen(BACKLOG))
        .and_then(|()| socket.set_nonblocking(true))
        .map_err(|e| fail(&e, &addr))?;
    tokio::net::TcpListener::from_std(socket.into()).map_err(|e| fail(&e, &addr))
}

// --- servers --------------------------------------------------------------------------------

enum Listening {
    Tcp(tokio::net::TcpListener),
    #[cfg(unix)]
    Unix(tokio::net::UnixListener, std::path::PathBuf),
    /// The pipe instance waiting for the next client. It is replaced by a new one before the
    /// connected one is handed out, so a client never finds no instance. `None` when making
    /// that instance failed (or its connect did); the next accept makes one again.
    #[cfg(windows)]
    Pipe(
        Option<Rc<tokio::net::windows::named_pipe::NamedPipeServer>>,
        String,
    ),
}

struct Server {
    /// `None` once closed.
    listening: RefCell<Option<Listening>>,
    handle: HandleId,
    closed: Cell<bool>,
    on_close: Notify,
}

#[derive(Clone)]
struct ServerResource(Rc<Server>);

fn server_of(state: &mut OpState, args: &[OpValue]) -> Result<Rc<Server>, OpError> {
    super::resource_of(state, args, "accept").map(|ServerResource(s)| s)
}

fn net_listen(state: &mut OpState, args: Vec<OpValue>) -> Result<OpValue, OpError> {
    let target = parse_target(&args)?;
    let (listening, address) = if target.ipc {
        listen_ipc(&target.path)?
    } else {
        let listener = bind_tcp(&target)?;
        let addr = listener
            .local_addr()
            .map_err(|e| OpError::from_io(&e, "listen", None))?;
        (Listening::Tcp(listener), address_info(&addr))
    };
    let handle = state.ref_handle();
    let rid = state.resources.add(ServerResource(Rc::new(Server {
        listening: RefCell::new(Some(listening)),
        handle,
        closed: Cell::new(false),
        on_close: Notify::new(),
    })));
    Ok(OpValue::Object(vec![
        ("rid".into(), number(rid)),
        ("address".into(), address),
    ]))
}

#[cfg(unix)]
fn listen_ipc(path: &str) -> Result<(Listening, OpValue), OpError> {
    let listener = tokio::net::UnixListener::bind(path)
        .map_err(|e| with_address(&e, "listen", path.to_owned(), None))?;
    Ok((
        Listening::Unix(listener, path.into()),
        OpValue::String(path.to_owned()),
    ))
}

#[cfg(windows)]
fn listen_ipc(path: &str) -> Result<(Listening, OpValue), OpError> {
    use windows_sys::Win32::Foundation::ERROR_ACCESS_DENIED;
    let server = tokio::net::windows::named_pipe::ServerOptions::new()
        .first_pipe_instance(true)
        .create(path)
        .map_err(|e| {
            // Another server has the name, as libuv reports it.
            if e.raw_os_error() == Some(ERROR_ACCESS_DENIED as i32) {
                with_address(
                    &io::Error::from_raw_os_error(10048),
                    "listen",
                    path.into(),
                    None,
                )
            } else {
                with_address(&e, "listen", path.into(), None)
            }
        })?;
    Ok((
        Listening::Pipe(Some(Rc::new(server)), path.to_owned()),
        OpValue::String(path.to_owned()),
    ))
}

fn net_close(state: &mut OpState, args: Vec<OpValue>) -> Result<OpValue, OpError> {
    let Some(ServerResource(server)) =
        super::rid_arg(&args).and_then(|rid| state.resources.take::<ServerResource>(rid))
    else {
        return Err(OpError::sys("EBADF", "close"));
    };
    server.closed.set(true);
    server.on_close.notify_waiters();
    state.release(server.handle);
    let listening = server.listening.borrow_mut().take();
    #[cfg(unix)]
    if let Some(Listening::Unix(listener, path)) = listening {
        drop(listener);
        let _ = std::fs::remove_file(path);
    }
    #[cfg(not(unix))]
    drop(listening);
    Ok(OpValue::Undefined)
}

fn net_ref(state: &mut OpState, args: Vec<OpValue>) -> Result<OpValue, OpError> {
    let server = server_of(state, &args)?;
    super::set_handle_ref(state, server.handle, &args);
    Ok(OpValue::Undefined)
}

fn net_accept(
    state: Rc<RefCell<OpState>>,
    args: Vec<OpValue>,
) -> LocalBoxFuture<'static, Result<OpValue, OpError>> {
    let server = server_of(&mut state.borrow_mut(), &args);
    Box::pin(async move {
        let server = server?;
        let accepted = {
            let mut closed = pin!(server.on_close.notified());
            closed.as_mut().enable();
            let mut accepting = pin!(accept(&server));
            poll_fn(|cx| {
                if server.closed.get() || closed.as_mut().poll(cx).is_ready() {
                    return Poll::Ready(Ok(None));
                }
                accepting.as_mut().poll(cx)
            })
            .await
        };
        let accepted = match accepted {
            Ok(Some(accepted)) => accepted,
            Ok(None) => return Ok(OpValue::Null),
            Err(e) => return Err(OpError::from_io(&e, "accept", None)),
        };
        let mut st = state.borrow_mut();
        let rid = st.resources.add(accepted.stream);
        let mut out = vec![("rid".to_owned(), number(rid))];
        if let Some(peer) = accepted.peer {
            out.push((
                "remoteAddress".into(),
                OpValue::String(peer.ip().to_string()),
            ));
            out.push(("remotePort".into(), number(peer.port())));
            out.push(("remoteFamily".into(), OpValue::String(family(&peer).into())));
        }
        Ok(OpValue::Object(out))
    })
}

struct Accepted {
    stream: IoResource,
    peer: Option<SocketAddr>,
}

fn tcp_stream(stream: tokio::net::TcpStream) -> IoResource {
    let (reader, writer) = stream.into_split();
    IoResource::duplex(reader, writer, true)
}

/// How long a server waits after an accept fails for a lasting reason (no descriptors left, a
/// pipe instance that cannot be made) before it reports it, so a server that keeps failing does
/// not spin. The caller accepts again after the report.
pub(super) const ACCEPT_RETRY: Duration = Duration::from_millis(50);

/// Whether an accept failure concerns only that connection (the client gave up), so the server
/// just takes the next one.
pub(super) fn is_transient(err: &io::Error) -> bool {
    matches!(
        err.kind(),
        io::ErrorKind::ConnectionAborted
            | io::ErrorKind::ConnectionReset
            | io::ErrorKind::Interrupted
            | io::ErrorKind::BrokenPipe
    )
}

/// The next connection, or `None` once the server is closed. Transient failures are skipped;
/// others are returned after [`ACCEPT_RETRY`].
async fn accept(server: &Server) -> io::Result<Option<Accepted>> {
    loop {
        match accept_once(server).await {
            Err(e) if is_transient(&e) => continue,
            Err(e) => {
                tokio::time::sleep(ACCEPT_RETRY).await;
                return Err(e);
            }
            ok => return ok,
        }
    }
}

async fn accept_once(server: &Server) -> io::Result<Option<Accepted>> {
    #[cfg(windows)]
    if matches!(&*server.listening.borrow(), Some(Listening::Pipe(..))) {
        return accept_pipe(server).await;
    }
    poll_fn(|cx| {
        let listening = server.listening.borrow();
        match &*listening {
            None => Poll::Ready(Ok(None)),
            Some(Listening::Tcp(listener)) => listener.poll_accept(cx).map_ok(|(stream, peer)| {
                Some(Accepted {
                    stream: tcp_stream(stream),
                    peer: Some(peer),
                })
            }),
            #[cfg(unix)]
            Some(Listening::Unix(listener, _)) => listener.poll_accept(cx).map_ok(|(stream, _)| {
                let (reader, writer) = stream.into_split();
                Some(Accepted {
                    stream: IoResource::duplex(reader, writer, true),
                    peer: None,
                })
            }),
            #[cfg(windows)]
            Some(Listening::Pipe(..)) => Poll::Ready(Ok(None)),
        }
    })
    .await
}

#[cfg(windows)]
async fn accept_pipe(server: &Server) -> io::Result<Option<Accepted>> {
    use tokio::net::windows::named_pipe::{NamedPipeServer, ServerOptions};
    // The instance to wait on: the current one, or a new one if the last attempt left none.
    let (pipe, path) = {
        let mut listening = server.listening.borrow_mut();
        let Some(Listening::Pipe(current, path)) = &mut *listening else {
            return Ok(None);
        };
        let pipe = match current {
            Some(pipe) => pipe.clone(),
            None => current
                .insert(Rc::new(ServerOptions::new().create(&*path)?))
                .clone(),
        };
        (pipe, path.clone())
    };
    let replace = |next: Option<NamedPipeServer>| -> bool {
        match &mut *server.listening.borrow_mut() {
            Some(Listening::Pipe(current, _)) => {
                *current = next.map(Rc::new);
                true
            }
            // Closed meanwhile.
            _ => false,
        }
    };
    if let Err(e) = pipe.connect().await {
        // This instance is spent (the client came and went); the next accept makes another.
        replace(None);
        return Err(e);
    }
    // The next instance first, so a client arriving now finds one. If it cannot be made, the
    // next accept tries again; this connection is good either way.
    if !replace(ServerOptions::new().create(&path).ok()) {
        return Ok(None);
    }
    let pipe =
        Rc::try_unwrap(pipe).map_err(|_| io::Error::other("the pipe instance is still shared"))?;
    let (reader, writer) = tokio::io::split(pipe);
    Ok(Some(Accepted {
        stream: IoResource::duplex(reader, writer, false),
        peer: None,
    }))
}

// --- clients --------------------------------------------------------------------------------

fn net_connect(
    state: Rc<RefCell<OpState>>,
    args: Vec<OpValue>,
) -> LocalBoxFuture<'static, Result<OpValue, OpError>> {
    let target = parse_target(&args);
    Box::pin(async move {
        let target = target?;
        let (stream, mut out) = if target.ipc {
            (connect_ipc(&target.path).await?, Vec::new())
        } else {
            let stream = connect_tcp(&target).await?;
            let peer = stream.peer_addr().ok();
            let local = stream.local_addr().ok();
            let mut out = Vec::new();
            if let Some(peer) = peer {
                out.push((
                    "remoteAddress".to_owned(),
                    OpValue::String(peer.ip().to_string()),
                ));
                out.push(("remotePort".into(), number(peer.port())));
                out.push(("remoteFamily".into(), OpValue::String(family(&peer).into())));
            }
            if let Some(local) = local {
                out.push((
                    "localAddress".into(),
                    OpValue::String(local.ip().to_string()),
                ));
                out.push(("localPort".into(), number(local.port())));
            }
            (tcp_stream(stream), out)
        };
        let rid = state.borrow_mut().resources.add(stream);
        out.insert(0, ("rid".into(), number(rid)));
        Ok(OpValue::Object(out))
    })
}

/// Connects to each address `host` resolves to in turn, as Node without `autoSelectFamily`
/// would to the first; the error is the last address's.
async fn connect_tcp(target: &Target) -> Result<tokio::net::TcpStream, OpError> {
    let host = target.host.as_deref().unwrap_or("localhost");
    let addrs: Vec<SocketAddr> = match host.parse::<IpAddr>() {
        Ok(ip) => vec![SocketAddr::new(ip, target.port)],
        Err(_) => tokio::net::lookup_host((host, target.port))
            .await
            .map_err(|_| resolve_error(host))?
            .collect(),
    };
    let mut last = None;
    for addr in addrs {
        match tokio::net::TcpStream::connect(addr).await {
            Ok(stream) => return Ok(stream),
            Err(e) => {
                last = Some(with_address(
                    &e,
                    "connect",
                    addr.ip().to_string(),
                    Some(addr.port()),
                ))
            }
        }
    }
    Err(last.unwrap_or_else(|| resolve_error(host)))
}

#[cfg(unix)]
async fn connect_ipc(path: &str) -> Result<IoResource, OpError> {
    let stream = tokio::net::UnixStream::connect(path)
        .await
        .map_err(|e| with_address(&e, "connect", path.to_owned(), None))?;
    let (reader, writer) = stream.into_split();
    Ok(IoResource::duplex(reader, writer, true))
}

#[cfg(windows)]
async fn connect_ipc(path: &str) -> Result<IoResource, OpError> {
    use tokio::net::windows::named_pipe::ClientOptions;
    use windows_sys::Win32::Foundation::ERROR_PIPE_BUSY;
    // Every instance busy: wait for one, as libuv's WaitNamedPipe does (for up to 30 s).
    let mut tries = 0;
    let client = loop {
        match ClientOptions::new().open(path) {
            Ok(client) => break client,
            Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY as i32) && tries < 600 => {
                tries += 1;
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            Err(e) => return Err(with_address(&e, "connect", path.to_owned(), None)),
        }
    };
    let (reader, writer) = tokio::io::split(client);
    Ok(IoResource::duplex(reader, writer, false))
}
