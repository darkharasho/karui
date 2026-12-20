//! The server side of `http` (`js/node/http.js` is the rest), on hyper 1 over HTTP/1.1.
//!
//! Ops:
//! - `httpListen({ host, port })` listens on TCP, as `netListen` does, and returns
//!   `{ rid, address }`. The server holds a liveness handle, ref'd until `httpRef(rid, false)`;
//!   each open connection holds one too, as a Node socket does;
//! - `httpNextRequest(rid)` resolves to the next request, `{ rid, method, url, headers: [[k, v]],
//!   bodyRid }`, or `null` once the server is closed and its connections have ended. The body is an
//!   `io.rs` stream read with `ioRead`. It is weak: the server's handle and its connections' keep
//!   the process alive;
//! - `httpRespond(rid, status, headers: [[k, v]], ...bodyChunks)` answers request `rid` with the
//!   whole body at once;
//! - `httpClose(rid)` stops listening and ends idle connections; the others end after their
//!   current response, as Node's `server.close()` does. It resolves once all have ended, and keeps
//!   the process alive until then;
//! - `httpRef(rid, refed)` refs or unrefs the server;
//! - `httpKeepAlive(rid, ms)` sets how long a keep-alive connection may stay idle after a response
//!   before it is closed (0: no limit). Node's default, `keepAliveTimeout` plus
//!   `keepAliveTimeoutBuffer`, is 6000 ms.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::convert::Infallible;
use std::future::{poll_fn, Future};
use std::io;
use std::pin::pin;
use std::rc::Rc;
use std::task::Poll;
use std::time::Duration;

use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper::header::{HeaderName, HeaderValue};
use hyper::{Request, Response, StatusCode};
use hyper_util::rt::{TokioIo, TokioTimer};
use tokio::sync::{oneshot, Notify};

use super::io::{IoResource, StreamReader};
use super::net::{address_info, bind_tcp, parse_target};
use super::{HandleId, LocalBoxFuture, OpError, OpRegistry, OpState, OpValue};

pub(super) fn register(registry: &mut OpRegistry) {
    registry.sync("httpListen", http_listen);
    registry.async_op_weak("httpNextRequest", http_next_request);
    registry.sync("httpRespond", http_respond);
    registry.async_op("httpClose", http_close);
    registry.sync("httpRef", http_ref);
    registry.sync("httpKeepAlive", http_keep_alive);
}

/// Node's `server.keepAliveTimeout + server.keepAliveTimeoutBuffer` by default.
const DEFAULT_KEEP_ALIVE: Duration = Duration::from_millis(5000 + 1000);

/// A request waiting for JS to take it.
struct Pending {
    method: String,
    url: String,
    headers: Vec<OpValue>,
    body: Incoming,
    respond: oneshot::Sender<Response<Full<Bytes>>>,
}

struct Server {
    /// Taken by the accept task when it starts; `None` in it once closed.
    listener: RefCell<Option<tokio::net::TcpListener>>,
    handle: HandleId,
    started: Cell<bool>,
    closed: Cell<bool>,
    connections: Cell<usize>,
    queue: RefCell<VecDeque<Pending>>,
    /// How long a connection may be idle after a response; `None`: no limit.
    keep_alive: Cell<Option<Duration>>,
    /// Notified (all waiters) when a request arrives, the server closes or a connection ends.
    changed: Notify,
}

impl Server {
    fn drained(&self) -> bool {
        self.closed.get() && self.connections.get() == 0 && self.queue.borrow().is_empty()
    }

    /// Waits until `done` holds, checking it after every change.
    async fn wait_for(&self, mut done: impl FnMut() -> bool) {
        loop {
            let mut changed = pin!(self.changed.notified());
            changed.as_mut().enable();
            if done() {
                return;
            }
            changed.await;
        }
    }
}

#[derive(Clone)]
struct ServerResource(Rc<Server>);

/// The response channel of a request JS has not answered yet.
struct Responder(oneshot::Sender<Response<Full<Bytes>>>);

fn server_of(state: &mut OpState, args: &[OpValue]) -> Result<Rc<Server>, OpError> {
    super::resource_of(state, args, "accept").map(|ServerResource(s)| s)
}

fn http_listen(state: &mut OpState, args: Vec<OpValue>) -> Result<OpValue, OpError> {
    let target = parse_target(&args)?;
    let listener = bind_tcp(&target)?;
    let addr = listener
        .local_addr()
        .map_err(|e| OpError::from_io(&e, "listen", None))?;
    let handle = state.ref_handle();
    let rid = state.resources.add(ServerResource(Rc::new(Server {
        listener: RefCell::new(Some(listener)),
        handle,
        started: Cell::new(false),
        closed: Cell::new(false),
        connections: Cell::new(0),
        queue: RefCell::default(),
        keep_alive: Cell::new(Some(DEFAULT_KEEP_ALIVE)),
        changed: Notify::new(),
    })));
    Ok(OpValue::Object(vec![
        ("rid".into(), OpValue::Number(rid.into())),
        ("address".into(), address_info(&addr)),
    ]))
}

fn http_ref(state: &mut OpState, args: Vec<OpValue>) -> Result<OpValue, OpError> {
    let server = server_of(state, &args)?;
    super::set_handle_ref(state, server.handle, &args);
    Ok(OpValue::Undefined)
}

fn http_keep_alive(state: &mut OpState, args: Vec<OpValue>) -> Result<OpValue, OpError> {
    let server = server_of(state, &args)?;
    let keep_alive = match args.get(1) {
        Some(OpValue::Number(ms)) if ms.is_finite() && *ms > 0.0 => {
            Some(Duration::from_secs_f64(ms / 1000.0))
        }
        _ => None,
    };
    server.keep_alive.set(keep_alive);
    // Connections waiting on the old limit pick up the new one.
    server.changed.notify_waiters();
    Ok(OpValue::Undefined)
}

/// Accepts connections until the server closes, serving each on a task of its own.
enum Accept {
    Closed,
    Changed,
    Done(io::Result<(tokio::net::TcpStream, std::net::SocketAddr)>),
}

async fn serve(state: Rc<RefCell<OpState>>, server: Rc<Server>) {
    let Some(listener) = server.listener.borrow_mut().take() else {
        return;
    };
    loop {
        // A fresh wait each time round, polled in the same pass that checks `closed`, so a
        // notification between the check and the wait is never lost.
        let accepted = {
            let mut changed = pin!(server.changed.notified());
            changed.as_mut().enable();
            poll_fn(|cx| {
                if server.closed.get() {
                    return Poll::Ready(Accept::Closed);
                }
                if changed.as_mut().poll(cx).is_ready() {
                    return Poll::Ready(Accept::Changed);
                }
                listener.poll_accept(cx).map(Accept::Done)
            })
            .await
        };
        match accepted {
            Accept::Closed => return,
            Accept::Changed => {}
            Accept::Done(Ok((stream, _))) => {
                server.connections.set(server.connections.get() + 1);
                let handle = state.borrow_mut().ref_handle();
                tokio::task::spawn_local(connection(state.clone(), server.clone(), stream, handle));
            }
            // A failed accept (the peer gave up, or no descriptors left) is skipped, after a
            // pause so that a lasting failure does not spin.
            Accept::Done(Err(e)) => {
                if !super::net::is_transient(&e) {
                    tokio::time::sleep(super::net::ACCEPT_RETRY).await;
                }
            }
        }
    }
}

async fn connection(
    state: Rc<RefCell<OpState>>,
    server: Rc<Server>,
    stream: tokio::net::TcpStream,
    handle: HandleId,
) {
    let queue_server = server.clone();
    let activity = Rc::new(Activity::default());
    let service_activity = activity.clone();
    let service = hyper::service::service_fn(move |request: Request<Incoming>| {
        let server = queue_server.clone();
        let activity = service_activity.clone();
        activity.begin();
        async move {
            let _answered = activity.end_on_drop();
            let (respond, response) = oneshot::channel();
            let (parts, body) = request.into_parts();
            let headers = parts
                .headers
                .iter()
                .map(|(name, value)| {
                    OpValue::Array(vec![
                        OpValue::String(name.as_str().to_owned()),
                        OpValue::String(super::latin1(value.as_bytes())),
                    ])
                })
                .collect();
            server.queue.borrow_mut().push_back(Pending {
                method: parts.method.as_str().to_owned(),
                url: parts.uri.to_string(),
                headers,
                body,
                respond,
            });
            server.changed.notify_waiters();
            // JS dropped the request unanswered (the runtime is going away).
            Ok::<_, Infallible>(response.await.unwrap_or_else(|_| {
                let mut response = Response::new(Full::new(Bytes::new()));
                *response.status_mut() = StatusCode::INTERNAL_SERVER_ERROR;
                response
            }))
        }
    });
    let mut builder = hyper::server::conn::http1::Builder::new();
    builder.timer(TokioTimer::new());
    let mut conn = pin!(builder.serve_connection(TokioIo::new(stream), service));
    let mut shutting_down = false;
    loop {
        // As in `serve`: a fresh wait each time round, polled in the pass that checks `closed`.
        let mut changed = pin!(server.changed.notified());
        changed.as_mut().enable();
        let mut active = pin!(activity.changed.notified());
        active.as_mut().enable();
        if !shutting_down && server.closed.get() {
            shutting_down = true;
            conn.as_mut().graceful_shutdown();
        }
        // Idle after a response: closed once the keep-alive time passes, as Node does.
        let idle_until = match (
            shutting_down,
            activity.idle_since.get(),
            server.keep_alive.get(),
        ) {
            (false, Some(since), Some(limit)) => Some(since + limit),
            _ => None,
        };
        let mut idle = pin!(idle_until.map(tokio::time::sleep_until));
        let step = poll_fn(|cx| {
            if conn.as_mut().poll(cx).is_ready() {
                return Poll::Ready(Step::Ended);
            }
            if shutting_down {
                return Poll::Pending;
            }
            if changed.as_mut().poll(cx).is_ready() || active.as_mut().poll(cx).is_ready() {
                return Poll::Ready(Step::Changed);
            }
            match idle.as_mut().as_pin_mut().map(|sleep| sleep.poll(cx)) {
                Some(Poll::Ready(())) => Poll::Ready(Step::IdleTimeout),
                _ => Poll::Pending,
            }
        })
        .await;
        match step {
            Step::Ended => break,
            Step::Changed => {}
            Step::IdleTimeout => {
                shutting_down = true;
                conn.as_mut().graceful_shutdown();
            }
        }
    }
    state.borrow_mut().release(handle);
    server.connections.set(server.connections.get() - 1);
    server.changed.notify_waiters();
}

/// What ended one wait of a connection task.
enum Step {
    Ended,
    Changed,
    IdleTimeout,
}

/// Whether a connection has a request in hand, and since when it has been idle after a response.
#[derive(Default)]
struct Activity {
    in_flight: Cell<usize>,
    /// `None` before the first response and while a request is being answered.
    idle_since: Cell<Option<tokio::time::Instant>>,
    changed: Notify,
}

impl Activity {
    fn begin(&self) {
        self.in_flight.set(self.in_flight.get() + 1);
        self.idle_since.set(None);
        self.changed.notify_waiters();
    }

    /// Ends the request when dropped, answered or not.
    fn end_on_drop(self: &Rc<Self>) -> impl Drop {
        struct End(Rc<Activity>);
        impl Drop for End {
            fn drop(&mut self) {
                let activity = &self.0;
                activity.in_flight.set(activity.in_flight.get() - 1);
                if activity.in_flight.get() == 0 {
                    activity.idle_since.set(Some(tokio::time::Instant::now()));
                }
                activity.changed.notify_waiters();
            }
        }
        End(self.clone())
    }
}

fn http_next_request(
    state: Rc<RefCell<OpState>>,
    args: Vec<OpValue>,
) -> LocalBoxFuture<'static, Result<OpValue, OpError>> {
    let server = server_of(&mut state.borrow_mut(), &args);
    // Accepting starts with the first wait for a request: this runs inside the event loop's
    // LocalSet, where the accept task can be spawned.
    if let Ok(server) = &server {
        if !server.started.replace(true) {
            tokio::task::spawn_local(serve(state.clone(), server.clone()));
        }
    }
    Box::pin(async move {
        let server = server?;
        server
            .wait_for(|| !server.queue.borrow().is_empty() || server.drained())
            .await;
        let Some(pending) = server.queue.borrow_mut().pop_front() else {
            return Ok(OpValue::Null);
        };
        let mut st = state.borrow_mut();
        let body = st.resources.add(IoResource::reader(StreamReader::new(
            pending.body.into_data_stream(),
            |e: hyper::Error| io::Error::other(e.to_string()),
        )));
        let rid = st.resources.add(Responder(pending.respond));
        Ok(OpValue::Object(vec![
            ("rid".into(), OpValue::Number(rid.into())),
            ("method".into(), OpValue::String(pending.method)),
            ("url".into(), OpValue::String(pending.url)),
            ("headers".into(), OpValue::Array(pending.headers)),
            ("bodyRid".into(), OpValue::Number(body.into())),
        ]))
    })
}

fn invalid(message: impl Into<String>) -> OpError {
    OpError::with_code("ERR_INVALID_ARG_VALUE", message)
}

/// A JS string whose code units are bytes, as Node writes header values.
fn latin1_bytes(text: &str) -> Vec<u8> {
    text.chars()
        .map(|c| u8::try_from(c as u32).unwrap_or(b'?'))
        .collect()
}

fn http_respond(state: &mut OpState, args: Vec<OpValue>) -> Result<OpValue, OpError> {
    let Some(Responder(respond)) = super::rid_arg(&args).and_then(|rid| state.resources.take(rid))
    else {
        return Err(OpError::sys("EBADF", "write"));
    };
    let mut args = args.into_iter().skip(1);
    let status = match args.next() {
        Some(OpValue::Number(n)) if (100.0..1000.0).contains(&n) && n.fract() == 0.0 => {
            StatusCode::from_u16(n as u16).map_err(|_| invalid(format!("status {n}")))?
        }
        other => return Err(invalid(format!("bad status {other:?}"))),
    };
    let mut response = Response::new(Full::new(Bytes::new()));
    *response.status_mut() = status;
    match args.next() {
        Some(OpValue::Array(pairs)) => {
            for pair in pairs {
                let OpValue::Array(kv) = pair else {
                    return Err(invalid("a header is not a [name, value] pair"));
                };
                let Ok([OpValue::String(name), OpValue::String(value)]) =
                    <[OpValue; 2]>::try_from(kv)
                else {
                    return Err(invalid("a header is not a [name, value] pair"));
                };
                let name = HeaderName::from_bytes(name.as_bytes())
                    .map_err(|_| invalid(format!("invalid header name {name:?}")))?;
                let value = HeaderValue::from_bytes(&latin1_bytes(&value))
                    .map_err(|_| invalid(format!("invalid value for header {name}")))?;
                response.headers_mut().append(name, value);
            }
        }
        Some(OpValue::Undefined) | None => {}
        _ => return Err(invalid("headers must be [name, value] pairs")),
    }
    let mut body = Vec::new();
    for chunk in args {
        match chunk {
            OpValue::Bytes(b) => body.extend_from_slice(&b),
            OpValue::String(s) => body.extend_from_slice(s.as_bytes()),
            _ => return Err(invalid("a body chunk must be a string or Uint8Array")),
        }
    }
    *response.body_mut() = Full::new(Bytes::from(body));
    // The connection is gone if this fails; the response has nowhere to go.
    let _ = respond.send(response);
    Ok(OpValue::Undefined)
}

fn http_close(
    state: Rc<RefCell<OpState>>,
    args: Vec<OpValue>,
) -> LocalBoxFuture<'static, Result<OpValue, OpError>> {
    let server = server_of(&mut state.borrow_mut(), &args);
    Box::pin(async move {
        let server = server?;
        if !server.closed.replace(true) {
            state.borrow_mut().release(server.handle);
            // Not started yet: nothing else will drop it.
            server.listener.borrow_mut().take();
            server.changed.notify_waiters();
        }
        server.wait_for(|| server.drained()).await;
        if let Some(rid) = super::rid_arg(&args) {
            state.borrow_mut().resources.close(rid);
        }
        Ok(OpValue::Undefined)
    })
}
