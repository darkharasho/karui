//! The single-instance lock. The endpoint is a Unix socket (`<userData>/KaruiSingleton`) or, on
//! Windows, a loopback listener named by that file; JS picks the path. The first instance listens. A later
//! one connects, sends one JSON line (`{ argv, cwd, additionalData }`), waits for the line `ok`,
//! and is told it did not get the lock. The same app running on Electron has the lock too, though
//! it can't be told. On Linux KarUI also has Chromium's lock, so that an Electron started
//! later finds it (`chromium.rs`).

#[cfg(target_os = "linux")]
mod chromium;
#[cfg(target_os = "linux")]
pub use chromium::tell_when_refused;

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
    registry.async_op_weak("instanceAcceptElectron", instance_accept_electron);
    registry.sync("instanceRelease", instance_release);
    registry.sync("instanceQuit", instance_quit);
}

/// What the first instance holds.
struct Lock {
    /// `None` while an accept has it.
    listener: Option<imp::Listener>,
    endpoint: String,
    released: Rc<Notify>,
    is_released: Rc<std::cell::Cell<bool>>,
    #[cfg(target_os = "linux")]
    chromium: std::sync::Arc<chromium::Lock>,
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
/// another instance has it (and has been told about this one, unless it runs on Electron or hangs).
fn instance_lock(state: &mut OpState, args: Vec<OpValue>) -> Result<OpValue, OpError> {
    let (endpoint, payload) = (text(&args, 0), text(&args, 1));
    if state.extra::<Lock>().is_some() {
        return Ok(OpValue::Bool(true));
    }
    if std::path::Path::new(&endpoint).parent().is_some_and(imp::electron_has) {
        return Ok(OpValue::Bool(false));
    }
    #[cfg(target_os = "linux")]
    if let Some(user_data) = std::path::Path::new(&endpoint).parent() {
        // Refused, the app does what it does beside a running one: HML quits.
        if !chromium::wait_for_quitting_karui(user_data, endpoint.as_ref()) {
            return Ok(OpValue::Bool(false));
        }
    }
    match imp::acquire(&endpoint, &payload).map_err(failure)? {
        Some(listener) => {
            #[cfg(target_os = "linux")]
            let chromium = {
                let user_data = std::path::Path::new(&endpoint).parent().unwrap_or(std::path::Path::new("."));
                match chromium::acquire(user_data) {
                    Ok(Some(lock)) => lock,
                    // Another app was faster.
                    other => {
                        imp::cleanup(&endpoint);
                        return other.map(|_| OpValue::Bool(false)).map_err(failure);
                    }
                }
            };
            state.put_extra(Lock {
                listener: Some(listener),
                endpoint,
                released: Rc::new(Notify::new()),
                is_released: Rc::new(std::cell::Cell::new(false)),
                #[cfg(target_os = "linux")]
                chromium,
            });
            Ok(OpValue::Bool(true))
        }
        None => Ok(OpValue::Bool(false)),
    }
}

/// `instanceRelease()`: gives the lock up; a pending accept resolves with `null`.
fn instance_release(state: &mut OpState, _: Vec<OpValue>) -> Result<OpValue, OpError> {
    #[cfg(target_os = "linux")]
    chromium::release(false);
    release_own(state);
    Ok(OpValue::Undefined)
}

/// `instanceQuit()`: gives KarUI's own lock up, as the app is about to end. Chromium's is kept
/// until [`leave_data_folder`], and nobody who asks for it meanwhile gets an answer before that.
fn instance_quit(state: &mut OpState, _: Vec<OpValue>) -> Result<OpValue, OpError> {
    #[cfg(target_os = "linux")]
    chromium::hold_until_exit();
    release_own(state);
    Ok(OpValue::Undefined)
}

/// Lets the next app have the data folder. For the last moment of the process, after everything
/// it writes there; the lock can't be taken again.
pub fn leave_data_folder() {
    #[cfg(target_os = "linux")]
    chromium::release(true);
}

fn release_own(state: &mut OpState) {
    if let Some(lock) = state.take_extra::<Lock>() {
        lock.is_released.set(true);
        lock.released.notify_waiters();
        imp::cleanup(&lock.endpoint);
        drop(lock.listener);
    }
}

/// `instanceAcceptElectron()`: as `instanceAccept`, for a second instance that runs on Electron.
/// An op of its own, as an accept that lost a race against another one could lose its message.
fn instance_accept_electron(
    _state: Rc<RefCell<OpState>>,
    _: Vec<OpValue>,
) -> LocalBoxFuture<'static, Result<OpValue, OpError>> {
    Box::pin(async move {
        #[cfg(target_os = "linux")]
        {
            let lock = _state.borrow_mut().extra::<Lock>().map(|lock| lock.chromium.clone());
            if let Some(lock) = lock {
                return Ok(lock.next_message().await.map_or(OpValue::Null, OpValue::String));
            }
        }
        Ok(OpValue::Null)
    })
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

/// Sends `payload` to the instance that holds the lock and waits for its `ok`. `false` when that
/// one ended or gave the lock up without an answer: nobody has the message then. One that hangs
/// still has the lock, and gets the message if it goes on.
fn notify_blocking<S: std::io::Read + std::io::Write>(
    mut stream: S,
    payload: &str,
) -> std::io::Result<bool> {
    use std::io::{BufRead, ErrorKind};
    let line = format!("{}\n", payload.replace('\n', " "));
    let mut reply = String::new();
    let answered = stream
        .write_all(line.as_bytes())
        .and_then(|()| stream.flush())
        .and_then(|()| std::io::BufReader::new(stream).read_line(&mut reply));
    match answered {
        Ok(read) => Ok(read > 0),
        Err(err) if matches!(err.kind(), ErrorKind::ConnectionReset | ErrorKind::ConnectionAborted | ErrorKind::BrokenPipe) => Ok(false),
        // Unix says the first, Windows the second.
        Err(err) if matches!(err.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
            eprintln!("single-instance lock: the running app has not answered in {IO_TIMEOUT:?}");
            Ok(true)
        }
        Err(err) => Err(err),
    }
}

/// The process that has the app running on Electron in `user_data`, if there is one. Not a KarUI,
/// though it has the same lock. Linux only: elsewhere it finds none.
#[cfg(unix)]
pub fn electron_holder(user_data: &std::path::Path) -> Option<u32> {
    #[cfg(target_os = "linux")]
    return karui_rescue::old_app::holder(user_data).filter(|holder| !holder.is_karui).map(|holder| holder.pid);
    #[cfg(not(target_os = "linux"))]
    {
        let _ = user_data;
        None
    }
}

#[cfg(unix)]
mod imp {
    use std::io::ErrorKind;
    use std::os::unix::net::UnixStream;
    use std::path::Path;

    use super::{converse, notify_blocking, IO_TIMEOUT};

    pub(super) type Listener = tokio::net::UnixListener;

    /// Whether the app runs on Electron in `user_data`.
    pub(super) fn electron_has(user_data: &Path) -> bool {
        super::electron_holder(user_data).is_some()
    }

    pub(super) fn acquire(endpoint: &str, payload: &str) -> Result<Option<Listener>, String> {
        let path = Path::new(endpoint);
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        for _ in 0..10 {
            match Listener::bind(path) {
                Ok(listener) => return Ok(Some(listener)),
                Err(err) if err.kind() == ErrorKind::AddrInUse => {}
                Err(err) => return Err(format!("{endpoint}: {err}")),
            }
            match UnixStream::connect(path) {
                Ok(stream) => {
                    let _ = stream.set_read_timeout(Some(IO_TIMEOUT));
                    let _ = stream.set_write_timeout(Some(IO_TIMEOUT));
                    if notify_blocking(stream, payload).map_err(|e| format!("{endpoint}: {e}"))? {
                        return Ok(None);
                    }
                    // It is ending: this one is the app next.
                    #[cfg(target_os = "linux")]
                    if !path.parent().is_some_and(|dir| super::chromium::wait_for_quitting_karui(dir, path)) {
                        return Ok(None);
                    }
                    #[cfg(not(target_os = "linux"))]
                    std::thread::sleep(std::time::Duration::from_millis(50));
                }
                // Nobody listens: a stale socket file. Remove it and take the lock.
                Err(err) if matches!(err.kind(), ErrorKind::ConnectionRefused | ErrorKind::NotFound) => {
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
    //! `<port> <token> <pid> <creation time, 100 ns units>`; a client must send the token with its
    //! payload, so another local program can't pose as a second instance. A file whose holder no
    //! longer runs is stale and taken over without connecting (Windows takes seconds to refuse a
    //! connection to a closed loopback port). So is a file nobody answers on.

    use std::hash::{BuildHasher, Hasher};
    use std::io::{ErrorKind, Write};
    use std::net::{SocketAddr, TcpStream};
    use std::path::Path;
    use std::time::Duration;

    use windows_sys::Win32::Foundation::{
        CloseHandle, GetLastError, ERROR_ACCESS_DENIED, FILETIME, HANDLE, STILL_ACTIVE,
    };
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcess, GetExitCodeProcess, GetProcessTimes, OpenProcess,
        PROCESS_QUERY_LIMITED_INFORMATION,
    };

    use super::{converse, notify_blocking, IO_TIMEOUT};

    /// The connect timeout for a file in the old `<port> <token>` format, which names no holder.
    const OLD_FORMAT_TIMEOUT: Duration = Duration::from_millis(250);

    pub(super) struct Listener {
        inner: tokio::net::TcpListener,
        token: String,
    }

    pub(super) use karui_rescue::old_app::electron_has;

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

    /// What the lock file says.
    struct Endpoint {
        port: u16,
        token: String,
        /// The holder's pid and creation time; `None` in the old two-field format.
        holder: Option<(u32, u64)>,
    }

    fn read_endpoint(path: &Path) -> Option<Endpoint> {
        let text = std::fs::read_to_string(path).ok()?;
        let fields: Vec<&str> = text.split_whitespace().collect();
        let (port, token, holder) = match fields[..] {
            [port, token] => (port, token, None),
            [port, token, pid, created] => {
                (port, token, Some((pid.parse().ok()?, created.parse().ok()?)))
            }
            _ => return None,
        };
        Some(Endpoint {
            port: port.parse().ok()?,
            token: token.to_owned(),
            holder,
        })
    }

    /// When the process behind `handle` started, in 100 ns units since 1601.
    pub(super) fn creation_time(handle: HANDLE) -> Option<u64> {
        let zero = FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        };
        let (mut created, mut exited, mut kernel, mut user) = (zero, zero, zero, zero);
        // SAFETY: the four out pointers are valid for the call.
        let ok = unsafe {
            GetProcessTimes(handle, &mut created, &mut exited, &mut kernel, &mut user)
        };
        (ok != 0).then(|| {
            u64::from(created.dwHighDateTime) << 32 | u64::from(created.dwLowDateTime)
        })
    }

    /// Whether the process that wrote the lock file still runs: `pid` exists, has not exited and
    /// started at `created` (otherwise the pid was reused).
    pub(super) fn holder_alive(pid: u32, created: u64) -> bool {
        // SAFETY: no pointers; the handle is closed below.
        let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if handle.is_null() {
            // A process we may not look at exists: let the connection decide.
            // SAFETY: reads this thread's last error.
            return unsafe { GetLastError() } == ERROR_ACCESS_DENIED;
        }
        let mut code = 0;
        // SAFETY: `handle` is open and `code` is valid for the call.
        let exited = unsafe { GetExitCodeProcess(handle, &mut code) } != 0
            && code != STILL_ACTIVE as u32;
        let alive = !exited && creation_time(handle) == Some(created);
        // SAFETY: `handle` came from `OpenProcess` and is closed once.
        unsafe { CloseHandle(handle) };
        alive
    }

    /// The lock file's contents for this process.
    fn endpoint_line(port: u16, token: &str) -> String {
        // SAFETY: the pseudo handle of this process needs no closing.
        match creation_time(unsafe { GetCurrentProcess() }) {
            Some(created) => format!("{port} {token} {} {created}", std::process::id()),
            None => format!("{port} {token}"),
        }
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
                    // One write, so a reader never sees part of the line.
                    file.write_all(endpoint_line(port, &token).as_bytes())
                        .map_err(|e| format!("{endpoint}: {e}"))?;
                    drop(file);
                    let inner = tokio::net::TcpListener::from_std(std_listener)
                        .map_err(|e| format!("{endpoint}: {e}"))?;
                    return Ok(Some(Listener { inner, token }));
                }
                Err(err) if err.kind() == ErrorKind::AlreadyExists => {}
                Err(err) => return Err(format!("{endpoint}: {err}")),
            }
            match read_endpoint(path) {
                // The holder is gone (or its pid now names another process).
                Some(Endpoint {
                    holder: Some((pid, created)),
                    ..
                }) if !holder_alive(pid, created) => {
                    let _ = std::fs::remove_file(path);
                }
                Some(Endpoint {
                    port,
                    token,
                    holder,
                }) => {
                    let address = SocketAddr::from(([127, 0, 0, 1], port));
                    let timeout = if holder.is_some() {
                        IO_TIMEOUT
                    } else {
                        OLD_FORMAT_TIMEOUT
                    };
                    match TcpStream::connect_timeout(&address, timeout) {
                        Ok(stream) => {
                            let _ = stream.set_read_timeout(Some(IO_TIMEOUT));
                            let _ = stream.set_write_timeout(Some(IO_TIMEOUT));
                            let told = notify_blocking(stream, &format!("{token}:{payload}"));
                            if told.map_err(|e| format!("{endpoint}: {e}"))? {
                                return Ok(None);
                            }
                            // It is ending, and its file goes with it or names no live process.
                            std::thread::sleep(Duration::from_millis(50));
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

    pub(super) fn electron_has(_: &std::path::Path) -> bool {
        false
    }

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

    #[test]
    fn exited_holder_with_an_open_handle_is_dead() {
        use std::os::windows::io::AsRawHandle;

        let mut child = std::process::Command::new("cmd")
            .args(["/c", "pause"])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let created = imp::creation_time(child.as_raw_handle().cast()).unwrap();
        assert!(imp::holder_alive(child.id(), created));
        assert!(!imp::holder_alive(child.id(), created + 1), "a reused pid");
        child.kill().unwrap();
        child.wait().unwrap();
        // `child` still holds a handle, so the pid can still be opened.
        assert!(!imp::holder_alive(child.id(), created));
    }

    /// As Chromium opens it: others may read, and it is deleted when closed.
    #[test]
    fn electrons_lockfile_counts_while_it_is_open() {
        use std::os::windows::fs::OpenOptionsExt;

        let endpoint = endpoint("electron");
        let dir = std::path::Path::new(&endpoint).parent().unwrap();
        assert!(!imp::electron_has(dir), "no lockfile");
        let mut options = std::fs::OpenOptions::new();
        let held = options.write(true).create(true).share_mode(1).custom_flags(0x0400_0000).open(dir.join("lockfile"));
        let held = held.unwrap();
        assert!(imp::electron_has(dir));
        drop(held);
        assert!(!imp::electron_has(dir), "closed");
        // After a power cut the file is still there.
        std::fs::write(dir.join("lockfile"), "").unwrap();
        assert!(!imp::electron_has(dir), "left behind");
    }

    /// It has the lock all the same, as in Electron.
    #[tokio::test]
    async fn a_holder_that_hangs_keeps_the_lock() {
        let endpoint = endpoint("hangs");
        let mut listener = imp::acquire(&endpoint, "first").unwrap().expect("the lock");
        // Blocks the only thread, so nothing answers.
        assert_eq!(imp::acquire(&endpoint, "second").map(|lock| lock.is_none()), Ok(true));
        let message = imp::next_message(&mut listener).await.unwrap();
        assert_eq!(message.as_deref(), Some("second"), "for when it goes on");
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
