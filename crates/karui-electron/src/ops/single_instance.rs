//! The single-instance lock. The endpoint is a Unix socket (`<userData>/KaruiSingleton`) or, on
//! Windows, a loopback listener named by that file; JS picks the path. The first instance listens. A later
//! one connects, sends one JSON line (`{ argv, cwd, additionalData }`), waits for the line `ok`,
//! and is told it did not get the lock.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use karui_js::{LocalBoxFuture, OpError, OpRegistry, OpState, OpValue};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::Notify;

const IO_TIMEOUT: Duration = Duration::from_secs(5);

pub(crate) fn register(registry: &mut OpRegistry) {
    registry.sync("instanceLock", instance_lock);
    // Weak: the lock alone does not keep the process alive (the app's UI link does).
    registry.async_op_weak("instanceAccept", instance_accept);
    registry.sync("instanceRelease", instance_release);
}

/// What the first instance holds.
struct Lock {
    /// `None` while an accept has it.
    listener: Option<imp::Listener>,
    endpoint: String,
    released: Rc<Notify>,
    is_released: Rc<std::cell::Cell<bool>>,
}

fn text(args: &[OpValue], i: usize) -> String {
    match args.get(i) {
        Some(OpValue::String(s)) => s.clone(),
        _ => String::new(),
    }
}

fn failure(err: impl std::fmt::Display) -> OpError {
    OpError::with_code("ERR_KARUI_SINGLE_INSTANCE", err.to_string())
}

/// `instanceLock(endpoint, payload)`: `true` when this process now holds the lock, `false` when
/// another instance has it (and has been told about this one).
fn instance_lock(state: &mut OpState, args: Vec<OpValue>) -> Result<OpValue, OpError> {
    let (endpoint, payload) = (text(&args, 0), text(&args, 1));
    if state.extra::<Lock>().is_some() {
        return Ok(OpValue::Bool(true));
    }
    match imp::acquire(&endpoint, &payload).map_err(failure)? {
        Some(listener) => {
            state.put_extra(Lock {
                listener: Some(listener),
                endpoint,
                released: Rc::new(Notify::new()),
                is_released: Rc::new(std::cell::Cell::new(false)),
            });
            Ok(OpValue::Bool(true))
        }
        None => Ok(OpValue::Bool(false)),
    }
}

/// `instanceRelease()`: gives the lock up; a pending `instanceAccept` resolves with `null`.
fn instance_release(state: &mut OpState, _: Vec<OpValue>) -> Result<OpValue, OpError> {
    if let Some(lock) = state.take_extra::<Lock>() {
        lock.is_released.set(true);
        lock.released.notify_waiters();
        imp::cleanup(&lock.endpoint);
        drop(lock.listener);
    }
    Ok(OpValue::Undefined)
}

/// `instanceAccept()`: the payload line of the next second instance, or `null` after release.
fn instance_accept(
    state: Rc<RefCell<OpState>>,
    _: Vec<OpValue>,
) -> LocalBoxFuture<'static, Result<OpValue, OpError>> {
    Box::pin(async move {
        let taken = {
            let mut state = state.borrow_mut();
            state.extra::<Lock>().and_then(|lock| {
                lock.listener
                    .take()
                    .map(|l| (l, lock.released.clone(), lock.is_released.clone()))
            })
        };
        let Some((mut listener, released, is_released)) = taken else {
            return Ok(OpValue::Null);
        };
        let result = loop {
            if is_released.get() {
                break None;
            }
            let notified = released.notified();
            tokio::pin!(notified);
            // Register for the notification before looking at the flag again.
            notified.as_mut().enable();
            if is_released.get() {
                break None;
            }
            let line = tokio::select! {
                _ = &mut notified => break None,
                line = imp::next_message(&mut listener) => line,
            };
            match line {
                Ok(Some(line)) => break Some(line),
                // A client that went away or sent nothing: wait for the next one.
                Ok(None) => continue,
                Err(err) => {
                    eprintln!("single-instance lock: {err}");
                    break None;
                }
            }
        };
        // Give the listener back unless the lock was released meanwhile.
        if !is_released.get() {
            if let Some(lock) = state.borrow_mut().extra::<Lock>() {
                lock.listener = Some(listener);
            }
        }
        Ok(result.map_or(OpValue::Null, OpValue::String))
    })
}

/// Reads one line from a connection and answers `ok`.
async fn converse<S>(stream: S) -> std::io::Result<Option<String>>
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    let read = tokio::time::timeout(IO_TIMEOUT, reader.read_line(&mut line)).await;
    match read {
        Ok(Ok(n)) if n > 0 => {}
        _ => return Ok(None),
    }
    let _ = reader.get_mut().write_all(b"ok\n").await;
    let _ = reader.get_mut().flush().await;
    Ok(Some(line.trim_end().to_owned()))
}

/// Sends `payload` to the instance that holds the lock and waits for its `ok`.
fn notify_blocking<S: std::io::Read + std::io::Write>(
    mut stream: S,
    payload: &str,
) -> std::io::Result<()> {
    use std::io::BufRead;
    stream.write_all(payload.replace('\n', " ").as_bytes())?;
    stream.write_all(b"\n")?;
    stream.flush()?;
    let mut reply = String::new();
    std::io::BufReader::new(stream).read_line(&mut reply)?;
    Ok(())
}

#[cfg(unix)]
mod imp {
    use std::io::ErrorKind;
    use std::os::unix::net::UnixStream;
    use std::path::Path;

    use super::{converse, notify_blocking, IO_TIMEOUT};

    pub(super) type Listener = tokio::net::UnixListener;

    pub(super) fn acquire(endpoint: &str, payload: &str) -> Result<Option<Listener>, String> {
        let path = Path::new(endpoint);
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        for attempt in 0..2 {
            match Listener::bind(path) {
                Ok(listener) => return Ok(Some(listener)),
                Err(err) if err.kind() == ErrorKind::AddrInUse => {}
                Err(err) => return Err(format!("{endpoint}: {err}")),
            }
            match UnixStream::connect(path) {
                Ok(stream) => {
                    let _ = stream.set_read_timeout(Some(IO_TIMEOUT));
                    let _ = stream.set_write_timeout(Some(IO_TIMEOUT));
                    notify_blocking(stream, payload).map_err(|e| format!("{endpoint}: {e}"))?;
                    return Ok(None);
                }
                // Nobody listens: a stale socket file. Remove it and take the lock.
                Err(err)
                    if attempt == 0
                        && matches!(
                            err.kind(),
                            ErrorKind::ConnectionRefused | ErrorKind::NotFound
                        ) =>
                {
                    let _ = std::fs::remove_file(path);
                }
                Err(err) => return Err(format!("{endpoint}: {err}")),
            }
        }
        Err(format!("{endpoint}: could not take the lock"))
    }

    pub(super) async fn next_message(listener: &mut Listener) -> std::io::Result<Option<String>> {
        let (stream, _) = listener.accept().await?;
        converse(stream).await
    }

    pub(super) fn cleanup(endpoint: &str) {
        let _ = std::fs::remove_file(endpoint);
    }
}

#[cfg(windows)]
mod imp {
    //! Windows: a named pipe was tried first and hung the process at exit in CI, so the lock is a
    //! loopback TCP listener instead. `<userData>/KaruiSingleton` is created exclusively and holds
    //! `<port> <token>`; a client must send the token with its payload, so another local program
    //! can't pose as a second instance. A file nobody answers on is stale and taken over.

    use std::hash::{BuildHasher, Hasher};
    use std::io::{ErrorKind, Write};
    use std::net::{SocketAddr, TcpStream};
    use std::path::Path;
    use std::time::Duration;

    use super::{converse, notify_blocking, IO_TIMEOUT};

    pub(super) struct Listener {
        inner: tokio::net::TcpListener,
        token: String,
    }

    fn token() -> String {
        let state = std::collections::hash_map::RandomState::new();
        let mut out = String::new();
        for salt in 0..2u8 {
            let mut hasher = state.build_hasher();
            hasher.write_u8(salt);
            hasher.write_u32(std::process::id());
            out.push_str(&format!("{:016x}", hasher.finish()));
        }
        out
    }

    fn read_endpoint(path: &Path) -> Option<(u16, String)> {
        let text = std::fs::read_to_string(path).ok()?;
        let (port, token) = text.trim().split_once(' ')?;
        Some((port.parse().ok()?, token.to_owned()))
    }

    pub(super) fn acquire(endpoint: &str, payload: &str) -> Result<Option<Listener>, String> {
        let path = Path::new(endpoint);
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let mut unreadable = 0;
        for _ in 0..60 {
            match std::fs::OpenOptions::new().write(true).create_new(true).open(path) {
                Ok(mut file) => {
                    let std_listener = std::net::TcpListener::bind(("127.0.0.1", 0))
                        .map_err(|e| format!("{endpoint}: {e}"))?;
                    std_listener
                        .set_nonblocking(true)
                        .map_err(|e| format!("{endpoint}: {e}"))?;
                    let port = std_listener
                        .local_addr()
                        .map_err(|e| format!("{endpoint}: {e}"))?
                        .port();
                    let token = token();
                    write!(file, "{port} {token}").map_err(|e| format!("{endpoint}: {e}"))?;
                    drop(file);
                    let inner = tokio::net::TcpListener::from_std(std_listener)
                        .map_err(|e| format!("{endpoint}: {e}"))?;
                    return Ok(Some(Listener { inner, token }));
                }
                Err(err) if err.kind() == ErrorKind::AlreadyExists => {}
                Err(err) => return Err(format!("{endpoint}: {err}")),
            }
            match read_endpoint(path) {
                Some((port, token)) => {
                    let address = SocketAddr::from(([127, 0, 0, 1], port));
                    match TcpStream::connect_timeout(&address, IO_TIMEOUT) {
                        Ok(stream) => {
                            let _ = stream.set_read_timeout(Some(IO_TIMEOUT));
                            let _ = stream.set_write_timeout(Some(IO_TIMEOUT));
                            notify_blocking(stream, &format!("{token}:{payload}"))
                                .map_err(|e| format!("{endpoint}: {e}"))?;
                            return Ok(None);
                        }
                        // Nobody listens: a stale file. Remove it and try to take the lock.
                        Err(_) => {
                            let _ = std::fs::remove_file(path);
                        }
                    }
                }
                None => {
                    // Empty: its creator may still be writing. Give it a moment, then call it stale.
                    unreadable += 1;
                    if unreadable > 10 {
                        let _ = std::fs::remove_file(path);
                    } else {
                        std::thread::sleep(Duration::from_millis(50));
                    }
                }
            }
        }
        Err(format!("{endpoint}: could not take the lock"))
    }

    pub(super) async fn next_message(listener: &mut Listener) -> std::io::Result<Option<String>> {
        let (stream, _) = listener.inner.accept().await?;
        let line = converse(stream).await?;
        let prefix = format!("{}:", listener.token);
        Ok(line.and_then(|l| l.strip_prefix(&prefix).map(str::to_owned)))
    }

    pub(super) fn cleanup(endpoint: &str) {
        let _ = std::fs::remove_file(endpoint);
    }
}

#[cfg(not(any(unix, windows)))]
mod imp {
    pub(super) struct Listener;

    pub(super) fn acquire(_: &str, _: &str) -> Result<Option<Listener>, String> {
        Err("the single-instance lock is not supported on this platform".into())
    }

    pub(super) async fn next_message(_: &mut Listener) -> std::io::Result<Option<String>> {
        Ok(None)
    }

    pub(super) fn cleanup(_: &str) {}
}

#[cfg(all(test, windows))]
mod tests {
    use std::time::{Duration, Instant};

    use super::imp;

    /// A lock file path in a fresh directory.
    fn endpoint(name: &str) -> String {
        let dir = std::env::temp_dir().join(format!("karui-lock-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("KaruiSingleton").to_str().unwrap().to_owned()
    }

    #[tokio::test]
    async fn dead_holder_lock_is_taken_without_connecting() {
        let endpoint = endpoint("dead");
        let port = std::net::TcpListener::bind(("127.0.0.1", 0))
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        std::fs::write(&endpoint, format!("{port} deadbeef 4294967 1")).unwrap();
        let start = Instant::now();
        let listener = imp::acquire(&endpoint, "{}").unwrap();
        let elapsed = start.elapsed();
        assert!(listener.is_some());
        assert!(elapsed < Duration::from_millis(100), "took {elapsed:?}");
        imp::cleanup(&endpoint);
    }

    #[tokio::test]
    async fn live_holder_still_gets_the_message() {
        let endpoint = endpoint("live");
        let mut listener = imp::acquire(&endpoint, "first").unwrap().expect("the lock");
        let second = endpoint.clone();
        let client = std::thread::spawn(move || imp::acquire(&second, "second").map(|l| l.is_none()));
        let message = tokio::time::timeout(Duration::from_secs(10), imp::next_message(&mut listener))
            .await
            .expect("a message from the second instance")
            .unwrap();
        assert_eq!(message.as_deref(), Some("second"));
        assert_eq!(client.join().unwrap(), Ok(true));
        imp::cleanup(&endpoint);
    }
}
