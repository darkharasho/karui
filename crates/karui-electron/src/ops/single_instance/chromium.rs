//! Linux: Chromium's own single-instance lock, held next to KarUI's so that the same app started
//! on Electron in this data folder finds KarUI as it would find itself. Written from
//! `chrome/browser/process_singleton_posix.cc` of Chromium 152.0.7977.167 with Electron 44.8's
//! patches to it, and checked against that Electron.
//!
//! In the data folder `SingletonLock` links to `<host>-<pid>`, `SingletonSocket` to a socket in a
//! private temp folder, and `SingletonCookie` to a random number that a link in that folder has
//! too. A second process connects, sends its folder and arguments, and closes its sending side:
//!
//! - `ACK`: it gives up, as the first one has its arguments.
//! - `SHUTDOWN`: it takes the lock, so the links must be gone by then.
//! - No answer in 20 s, or an end without one: it kills the process in `SingletonLock`.
//! - It can't connect: it takes the lock at once, unless that process is called `chrome`. So the
//!   socket must be there whenever the lock is.

use std::collections::VecDeque;
use std::ffi::{CString, OsStr, OsString};
use std::io::{self, ErrorKind, Read, Write};
use std::net::Shutdown;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::symlink;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use karui_rescue::old_app::{Holder, KARUI_FOLDER_PREFIX as FOLDER_PREFIX, LOCK, SOCKET, holder, is_karuis, lock_pid};
use tokio::sync::Notify;

const COOKIE: &str = "SingletonCookie";
/// How long Chromium waits for an answer before it kills the process that has the lock.
const PATIENCE: Duration = Duration::from_secs(20);
/// Electron's limit. A longer message is dropped but answered.
const MAX_MESSAGE: usize = 32 * 1024 * 1024;
/// Clients that are read from or wait for an answer; more stay in the socket's queue.
const MAX_CLIENTS: usize = 16;
/// A client writes as soon as it has connected, so at exit this is plenty.
const LAST_MESSAGES: Duration = Duration::from_millis(250);
/// How long to wait for one that was told to go ahead to have the lock and its socket, before the
/// next is told. An Electron took 0.3 ms, and at most 3.4 on a PC with twice as many busy threads as
/// it can run. So only one that died, or ended without the lock, takes this long, or a live one that
/// this process can't see: in another PID or network namespace, or with no `/proc` to read.
const TURN: Duration = Duration::from_millis(100);
/// The same for all of them together: the app's end, and an update's new app, wait for it. So does
/// `app.releaseSingleInstanceLock()`, which with launches waiting can block for about 0.55 s
/// ([`LAST_MESSAGES`] and this).
const TURNS: Duration = Duration::from_millis(300);
/// A new Electron has the lock for a moment before it has the socket.
const STARTING: Duration = Duration::from_secs(1);
/// How long to look whether a starting Electron took the new lock for a stale one.
const SETTLE: Duration = Duration::from_millis(3);
/// How long a killed process may take to be gone.
const DYING: Duration = Duration::from_secs(5);
const POLL: Duration = Duration::from_millis(10);
const TURN_POLL: Duration = Duration::from_millis(1);

/// The lock this process has. Process-wide, as it is given up by whichever thread ends the
/// process.
static HELD: Mutex<Holding> = Mutex::new(Holding { lock: None, over: false });

/// Set for a launch with a window, by [`tell_when_refused`].
static APP_NAME: OnceLock<String> = OnceLock::new();

struct Holding {
    lock: Option<Arc<Lock>>,
    /// The process is ending: the lock can't be taken any more.
    over: bool,
}

pub(super) struct Lock {
    user_data: PathBuf,
    folder: PathBuf,
    /// What the three links in the data folder say.
    links: [(&'static str, PathBuf); 3],
    listener: UnixListener,
    inbox: Mutex<Inbox>,
    /// A message came, or the lock is no longer answered for.
    news: Notify,
    /// One client fewer, or the listener is done.
    fewer: Condvar,
}

#[derive(Default)]
struct Inbox {
    messages: VecDeque<Message>,
    readers: usize,
    listening: bool,
    /// Messages stay unanswered until the process ends.
    quitting: bool,
    released: bool,
    /// Everybody who waited was told to go ahead, and so is whoever still comes.
    is_over: bool,
}

struct Message {
    payload: String,
    client: UnixStream,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Waits for a KarUI that is quitting: it no longer has KarUI's own lock, `endpoint`, but still
/// this one. If it never ends it is killed, as Chromium does with an app that hangs. `false` when
/// it is there even so, or can't be told from another program: the folder is not free then.
pub(super) fn wait_for_quitting_karui(user_data: &Path, endpoint: &Path) -> bool {
    wait_or_end(user_data, endpoint, quit_limit(), end)
}

/// `end` is [`end`], except in a test.
fn wait_or_end(user_data: &Path, endpoint: &Path, limit: Duration, mut end: impl FnMut(&Path, Holder) -> bool) -> bool {
    let mut deadline = Instant::now() + limit;
    let mut is_ended = false;
    while let Some(old) = holder(user_data).filter(|old| old.is_karui) {
        if old.pid == std::process::id() || UnixStream::connect(endpoint).is_ok() {
            return true;
        }
        if Instant::now() >= deadline {
            if !is_ended && end(user_data, old) {
                is_ended = true;
                deadline = Instant::now() + DYING;
            } else if holder(user_data).is_some_and(|now| now.pid == old.pid) {
                refuse(user_data, old);
                return false;
            } else {
                // It has ended meanwhile. If another one took its place, that one gets its own time.
                is_ended = false;
                deadline = Instant::now() + limit;
            }
        }
        std::thread::sleep(POLL);
    }
    true
}

fn refuse(user_data: &Path, holder: Holder) {
    let (pid, folder) = (holder.pid, user_data.display());
    karui_rescue::log(format_args!("single-instance lock: process {pid} may still use {folder}, so this one doesn't"));
    if let Some(name) = APP_NAME.get() {
        karui_rescue::dialog::tell(name, &format!("{name} is still closing. Close it and start {name} again."));
    }
}

/// From now on, a launch that ends because the data folder isn't free says so in a dialog too.
/// `app_name` is what users know the app as.
pub fn tell_when_refused(app_name: String) {
    let _ = APP_NAME.set(app_name);
}

/// Only a test build reads the variable.
fn quit_limit() -> Duration {
    #[cfg(any(test, feature = "test-support"))]
    if let Some(ms) = std::env::var("KARUI_TEST_QUIT_MS").ok().and_then(|ms| ms.parse().ok()) {
        return Duration::from_millis(ms);
    }
    PATIENCE
}

/// Kills `old`. `false`, and nothing was killed, unless it was seen with this folder's socket, now
/// too. A kernel before 5.3 has no pidfd, and without one the number might be another process's by
/// the time of the kill.
fn end(user_data: &Path, old: Holder) -> bool {
    if !old.is_seen {
        return false;
    }
    // SAFETY: takes two integers and makes a new file descriptor, or fails.
    let process = unsafe { libc::syscall(libc::SYS_pidfd_open, old.pid as libc::pid_t, 0) };
    if process < 0 {
        return false;
    }
    // SAFETY: just made, and nobody else's.
    let process = unsafe { OwnedFd::from_raw_fd(process as RawFd) };
    // The descriptor stays with one process. That this is the one with the socket is known only by
    // looking now that it is open.
    if holder(user_data) != Some(old) {
        return false;
    }
    let no_info = std::ptr::null::<libc::siginfo_t>();
    // SAFETY: the descriptor is open, and a null `siginfo_t` is allowed. It reaches only the
    // process the descriptor is for, or none if that one has ended.
    let sent = unsafe { libc::syscall(libc::SYS_pidfd_send_signal, process.as_raw_fd(), libc::SIGKILL, no_info, 0) };
    if sent != 0 {
        return false;
    }
    eprintln!("single-instance lock: process {} did not finish quitting and is ended", old.pid);
    true
}

/// Takes Chromium's lock in `user_data` and answers on its socket from now on. `None` when the
/// app runs on Electron there, or a KarUI does not finish quitting. The caller has KarUI's own lock, so no other KarUI does this now.
pub(super) fn acquire(user_data: &Path) -> io::Result<Option<Arc<Lock>>> {
    let (folder, listener) = listen()?;
    let taken = random().and_then(|cookie| {
        let links = [
            (SOCKET, folder.join(SOCKET)),
            (COOKIE, PathBuf::from(cookie)),
            (LOCK, PathBuf::from(own_lock())),
        ];
        symlink(&links[1].1, folder.join(COOKIE))?;
        let taken = take(user_data, &links);
        if !matches!(taken, Ok(true)) {
            undo(user_data, &links);
        }
        Ok(taken?.then_some(links))
    });
    let links = match taken {
        Ok(Some(links)) => links,
        other => {
            // An Electron may have connected already. It has the lock, or will try for it.
            let _ = listener.set_nonblocking(true);
            let _ = std::fs::remove_dir_all(&folder);
            while let Ok((client, _)) = listener.accept() {
                let _ = read_message(&client, Instant::now() + LAST_MESSAGES);
                answer(&client, b"SHUTDOWN");
            }
            return other.map(|_| None);
        }
    };
    let inbox = Mutex::new(Inbox { listening: true, ..Inbox::default() });
    let user_data = user_data.to_owned();
    let new = Arc::new(Lock { user_data, folder, links, listener, inbox, news: Notify::new(), fewer: Condvar::new() });
    let server = new.clone();
    if let Err(err) = std::thread::Builder::new().name("singleton".into()).spawn(move || server.serve()) {
        lock(&new.inbox).listening = false;
        new.release();
        return Err(err);
    }
    let mut held = lock(&HELD);
    if held.over {
        new.release();
        return Ok(None);
    }
    if let Some(old) = held.lock.replace(new.clone()) {
        old.release();
    }
    Ok(Some(new))
}

/// Stops answering, for a process that is about to end: Chromium's clients then wait until
/// [`release`], and none of them takes the folder before.
pub(super) fn hold_until_exit() {
    if let Some(held) = &lock(&HELD).lock {
        lock(&held.inbox).quitting = true;
        held.news.notify_waiters();
    }
}

/// Gives the lock up. `at_exit`: for good, since the process ends now.
pub(super) fn release(at_exit: bool) {
    let mut held = lock(&HELD);
    held.over |= at_exit;
    if let Some(lock) = held.lock.take() {
        lock.release();
    }
}

fn own_lock() -> OsString {
    let mut name = [0u8; 256];
    // SAFETY: the buffer is valid for its length, less one byte that stays 0.
    unsafe { libc::gethostname(name.as_mut_ptr().cast(), name.len() - 1) };
    let mut target = name.iter().copied().take_while(|&b| b != 0).collect::<Vec<u8>>();
    target.extend(format!("-{}", std::process::id()).bytes());
    OsString::from_vec(target)
}

fn random() -> io::Result<String> {
    let mut bytes = [0u8; 8];
    getrandom::fill(&mut bytes).map_err(|err| io::Error::other(err.to_string()))?;
    Ok(u64::from_ne_bytes(bytes).to_string())
}

/// A socket in a new folder only this user can open.
fn listen() -> io::Result<(PathBuf, UnixListener)> {
    let mut result = Err(ErrorKind::NotFound.into());
    // A long `TMPDIR` makes a path that a socket can't have.
    for parent in [std::env::temp_dir(), PathBuf::from("/tmp")] {
        let template = parent.join(format!("{FOLDER_PREFIX}XXXXXX"));
        let mut template = CString::new(template.into_os_string().into_vec())?.into_bytes_with_nul();
        // SAFETY: a NUL-terminated buffer that `mkdtemp` may write to. It makes the folder 0700.
        if unsafe { libc::mkdtemp(template.as_mut_ptr().cast()) }.is_null() {
            result = Err(io::Error::last_os_error());
            continue;
        }
        template.pop();
        let folder = PathBuf::from(OsString::from_vec(template));
        match UnixListener::bind(folder.join(SOCKET)) {
            Ok(listener) => return Ok((folder, listener)),
            Err(err) => result = Err(err),
        }
        let _ = std::fs::remove_dir_all(&folder);
    }
    result
}

/// Makes the three links, or none and returns `false` when a running app has the lock.
///
/// An Electron that can't connect removes any lock it then sees. So where nothing is left of an
/// earlier run, the socket's links are made before the lock. Where something is, only having the
/// lock allows replacing them: they may be those of an Electron that just started.
fn take(user_data: &Path, links: &[(&'static str, PathBuf); 3]) -> io::Result<bool> {
    let [socket, cookie, own] = links;
    let deadline = Instant::now() + PATIENCE;
    while Instant::now() < deadline {
        let path = user_data.join(own.0);
        // Ready to be renamed: until they are there, an Electron takes the new lock for a stale one.
        for (name, target) in [socket, cookie] {
            prepare(user_data, name, target)?;
        }
        let is_locked = match std::fs::read_link(&path) {
            Ok(found) => {
                match holder(user_data) {
                    Some(Holder { is_karui: false, .. }) => return Ok(false),
                    Some(Holder { is_karui: true, pid, .. }) if pid != std::process::id() => {
                        std::thread::sleep(POLL);
                        continue;
                    }
                    _ if is_starting(&path, &found) => {
                        std::thread::sleep(POLL);
                        continue;
                    }
                    _ => {}
                }
                swap(user_data, own.0, &found, &own.1)?
            }
            Err(err) if err.kind() == ErrorKind::NotFound => {
                for (name, target) in [socket, cookie] {
                    new_link(target, &user_data.join(name))?;
                }
                new_link(&own.1, &path)?
            }
            Err(err) => return Err(err),
        };
        if is_locked {
            // Whoever had this one has ended, or never had the lock.
            let left = std::fs::read_link(user_data.join(socket.0)).ok().filter(|left| left != &socket.1);
            // Renaming one link to another with the same target changes nothing.
            for (name, _) in [socket, cookie] {
                std::fs::rename(spare(user_data, name), user_data.join(name))?;
            }
            if let Some(folder) = left.as_deref().and_then(Path::parent).filter(|folder| is_karuis(folder)) {
                let _ = std::fs::remove_file(folder.join(SOCKET));
                let _ = std::fs::remove_file(folder.join(COOKIE));
                let _ = std::fs::remove_dir(folder);
            }
            std::thread::sleep(SETTLE);
            if links.iter().all(|(name, target)| is_link_to(&user_data.join(name), target)) {
                return Ok(true);
            }
        }
        undo(user_data, links);
    }
    if let Some(holder) = holder(user_data) {
        refuse(user_data, holder);
        return Ok(false);
    }
    Err(io::Error::new(ErrorKind::TimedOut, format!("{}: could not take Chromium's lock", user_data.display())))
}

fn undo(user_data: &Path, links: &[(&'static str, PathBuf); 3]) {
    for (name, target) in links {
        remove(user_data, name, target);
        let _ = std::fs::remove_file(spare(user_data, name));
    }
}

/// Whether the lock is so new that its process may not have made the socket yet.
fn is_starting(path: &Path, target: &Path) -> bool {
    let pid = lock_pid(target).filter(|&pid| pid != std::process::id());
    let age = std::fs::symlink_metadata(path).and_then(|link| link.modified()).map(|made| SystemTime::now().duration_since(made));
    pid.is_some_and(|pid| Path::new(&format!("/proc/{pid}")).exists()) && age.is_ok_and(|age| age.is_ok_and(|age| age < STARTING))
}

fn is_link_to(path: &Path, target: &Path) -> bool {
    std::fs::read_link(path).is_ok_and(|to| to == target)
}

/// Whether the link was made, rather than there already.
fn new_link(target: &Path, path: &Path) -> io::Result<bool> {
    match symlink(target, path) {
        Ok(()) => Ok(true),
        Err(err) if err.kind() == ErrorKind::AlreadyExists => Ok(false),
        Err(err) => Err(err),
    }
}

/// A name no other process uses.
fn spare(user_data: &Path, name: &str) -> PathBuf {
    user_data.join(format!("{name}.karui-{}", std::process::id()))
}

fn prepare(user_data: &Path, name: &str, target: &Path) -> io::Result<PathBuf> {
    let spare = spare(user_data, name);
    let _ = std::fs::remove_file(&spare);
    symlink(target, &spare)?;
    Ok(spare)
}

/// Puts a link to `new` in the place of the one to `old`. `false`, and nothing has changed, when
/// another process replaced it first.
fn swap(user_data: &Path, name: &str, old: &Path, new: &Path) -> io::Result<bool> {
    let (path, spare) = (user_data.join(name), prepare(user_data, name, new)?);
    let result = match rename(&spare, &path, libc::RENAME_EXCHANGE) {
        Ok(()) if is_link_to(&spare, old) => Ok(true),
        Ok(()) => rename(&spare, &path, libc::RENAME_EXCHANGE).map(|()| false),
        // Gone, or a file system that can't exchange two names.
        Err(_) => {
            remove(user_data, name, old);
            new_link(new, &path)
        }
    };
    let _ = std::fs::remove_file(&spare);
    result
}

/// Removes the link if it is still the one to `target`, and never another process's.
fn remove(user_data: &Path, name: &str, target: &Path) {
    let (path, spare) = (user_data.join(name), user_data.join(format!("{name}.karui-old-{}", std::process::id())));
    if !is_link_to(&path, target) || std::fs::rename(&path, &spare).is_err() {
        return;
    }
    if is_link_to(&spare, target) || rename(&spare, &path, libc::RENAME_NOREPLACE).is_err() {
        let _ = std::fs::remove_file(&spare);
    }
}

fn rename(from: &Path, to: &Path, flags: libc::c_uint) -> io::Result<()> {
    let (from, to) = (CString::new(from.as_os_str().as_bytes())?, CString::new(to.as_os_str().as_bytes())?);
    // SAFETY: two NUL-terminated paths that outlive the call.
    match unsafe { libc::renameat2(libc::AT_FDCWD, from.as_ptr(), libc::AT_FDCWD, to.as_ptr(), flags) } {
        0 => Ok(()),
        _ => Err(io::Error::last_os_error()),
    }
}

impl Lock {
    /// The next second instance's message as `{ argv, cwd, additionalData }`, which is then
    /// answered; `None` once the lock is no longer answered for.
    ///
    /// Answered here, by the thread that runs the app, and not where it is read: an app that
    /// hangs must not look alive for ever.
    pub(super) async fn next_message(&self) -> Option<String> {
        loop {
            let news = self.news.notified();
            tokio::pin!(news);
            // Register for the notification before looking.
            news.as_mut().enable();
            {
                let mut inbox = lock(&self.inbox);
                if inbox.quitting || inbox.released {
                    return None;
                }
                if let Some(message) = inbox.messages.pop_front() {
                    answer(&message.client, b"ACK");
                    self.fewer.notify_all();
                    return Some(message.payload);
                }
            }
            news.await;
        }
    }

    fn serve(self: Arc<Self>) {
        // `release` shuts the socket down, which ends this once nobody is left in the queue.
        loop {
            let client = match self.listener.accept() {
                Ok((client, _)) => client,
                Err(err) if err.kind() == ErrorKind::Interrupted => continue,
                Err(_) if lock(&self.inbox).released => break,
                // Out of files, say.
                Err(_) => {
                    std::thread::sleep(POLL);
                    continue;
                }
            };
            let mut inbox = lock(&self.inbox);
            while !inbox.released && inbox.readers + inbox.messages.len() >= MAX_CLIENTS {
                inbox = self.fewer.wait(inbox).unwrap_or_else(PoisonError::into_inner);
            }
            inbox.readers += 1;
            drop(inbox);
            let lock = self.clone();
            let reader = std::thread::Builder::new().name("singleton client".into());
            if reader.spawn(move || lock.receive(client)).is_err() {
                self.reader_done();
            }
        }
        lock(&self.inbox).listening = false;
        self.fewer.notify_all();
    }

    fn receive(&self, client: UnixStream) {
        let message = read_message(&client, Instant::now() + PATIENCE);
        let mut inbox = lock(&self.inbox);
        if inbox.is_over {
            answer(&client, b"SHUTDOWN");
        } else if inbox.released {
            // Whatever it said, it goes for the lock when its turn comes.
            inbox.messages.push_back(Message { payload: String::new(), client });
        } else {
            match message {
                Ok(Some(payload)) => {
                    inbox.messages.push_back(Message { payload, client });
                    self.news.notify_waiters();
                }
                // Too long: a client without an answer would kill this process.
                Ok(None) => {
                    answer(&client, b"ACK");
                }
                Err(_) => {}
            }
        }
        drop(inbox);
        self.reader_done();
    }

    fn reader_done(&self) {
        lock(&self.inbox).readers -= 1;
        self.fewer.notify_all();
    }

    /// Removes the links, then tells every client still waiting to go ahead. In this order: a
    /// client that is told so while the lock is there gives up. And they must be told: one that
    /// only sees the connection end kills the process in the lock, by then perhaps the next app.
    ///
    /// One at a time: an Electron has the lock before its socket. Another that comes in between
    /// ends as if it had handed over its arguments, but nobody has them.
    fn release(&self) {
        self.release_within(TURN, TURNS);
    }

    fn release_within(&self, turn: Duration, turns: Duration) {
        undo(&self.user_data, &self.links);
        let _ = std::fs::remove_dir_all(&self.folder);
        lock(&self.inbox).released = true;
        self.news.notify_waiters();
        self.fewer.notify_all();
        // SAFETY: the listener is open. New connections are refused, those waiting are served.
        unsafe { libc::shutdown(self.listener.as_raw_fd(), libc::SHUT_RDWR) };
        let inbox = lock(&self.inbox);
        let left = |inbox: &mut Inbox| inbox.listening || inbox.readers > 0;
        drop(self.fewer.wait_timeout_while(inbox, LAST_MESSAGES, left).unwrap_or_else(PoisonError::into_inner));
        let end = Instant::now() + turns;
        let mut is_next_expected = false;
        while let Some(Message { client, .. }) = self.next_waiting() {
            let limit = end.min(Instant::now() + turn);
            while Instant::now() < limit && !is_settled(&self.user_data, is_next_expected) {
                std::thread::sleep(TURN_POLL);
            }
            // One that is gone won't take the lock.
            is_next_expected = answer(&client, b"SHUTDOWN");
        }
    }

    fn next_waiting(&self) -> Option<Message> {
        let mut inbox = lock(&self.inbox);
        let next = inbox.messages.pop_front();
        inbox.is_over = next.is_none();
        next
    }
}

/// Whether another process can try for the lock in `user_data` without coming between the two steps
/// of one that takes it. Free is not settled when somebody is expected to take it.
fn is_settled(user_data: &Path, is_next_expected: bool) -> bool {
    let is_free = std::fs::read_link(user_data.join(LOCK)).is_err();
    if is_free { !is_next_expected } else { holder(user_data).is_some() && is_listening(user_data) }
}

/// Whether the socket in `user_data` takes connections. Asked of the kernel: Electron logs an empty
/// connection as an error and keeps it for 20 s.
fn is_listening(user_data: &Path) -> bool {
    /// `__SO_ACCEPTCON`, in the fourth field of `/proc/net/unix`.
    const LISTENS: u32 = 0x10000;
    let Ok(socket) = std::fs::read_link(user_data.join(SOCKET)) else { return false };
    let sockets = std::fs::read("/proc/net/unix").unwrap_or_default();
    let suffix = format!(" {}", socket.to_string_lossy());
    String::from_utf8_lossy(&sockets).lines().filter_map(|line| line.strip_suffix(&suffix)?.split_whitespace().nth(3)).any(|flags| {
        u32::from_str_radix(flags, 16).is_ok_and(|flags| flags & LISTENS != 0)
    })
}

/// The client reads until the end, so an answer without one is none. `false` when it is gone.
fn answer(mut client: &UnixStream, token: &[u8]) -> bool {
    let is_told = client.write_all(token).is_ok();
    let _ = client.shutdown(Shutdown::Write);
    is_told
}

/// Reads until the client has said everything. `None` for a message that is too long.
fn read_message(mut client: &UnixStream, deadline: Instant) -> io::Result<Option<String>> {
    let (mut message, mut is_too_long) = (Vec::new(), false);
    let mut chunk = [0u8; 16 * 1024];
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(ErrorKind::TimedOut.into());
        }
        client.set_read_timeout(Some(left))?;
        match client.read(&mut chunk) {
            Ok(0) => break,
            Ok(_) if is_too_long => {}
            Ok(n) if message.len() + n > MAX_MESSAGE => {
                is_too_long = true;
                message = Vec::new();
            }
            Ok(n) => message.extend_from_slice(&chunk[..n]),
            Err(err) if err.kind() == ErrorKind::Interrupted => {}
            Err(err) => return Err(err),
        }
    }
    if is_too_long {
        return Ok(None);
    }
    parse(&message).map(Some).ok_or_else(|| ErrorKind::InvalidData.into())
}

/// `START`, the working directory, the number of arguments and the arguments, each but the last
/// followed by a 0 byte. Then, if the app passed any, the length of `additionalData` and the data,
/// in a form of V8's that KarUI can't read; it is left out.
fn parse(message: &[u8]) -> Option<String> {
    let mut fields = message.split(|&b| b == 0);
    if fields.next()? != b"START" {
        return None;
    }
    let cwd = OsStr::from_bytes(fields.next()?).to_string_lossy();
    let count: usize = std::str::from_utf8(fields.next()?).ok()?.parse().ok()?;
    let argv: Vec<_> = fields.take(count).map(String::from_utf8_lossy).collect();
    if argv.len() != count {
        return None;
    }
    // Chromium adds it to its own arguments for this message only, and takes it out again.
    let argv: Vec<_> = argv.iter().filter(|arg| !arg.starts_with("--xdg-activation-token=")).collect();
    Some(serde_json::json!({ "argv": argv, "cwd": cwd, "additionalData": {} }).to_string())
}

#[cfg(test)]
// Each test has a runtime of its own, so holding ONE_AT_A_TIME across an await blocks no other task.
#[allow(clippy::await_holding_lock)]
mod tests {
    use super::*;

    /// There is one lock to a process.
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

    struct Folder(PathBuf);

    impl Folder {
        fn new(test: &str) -> Folder {
            let folder = std::env::temp_dir().join(format!("karui-chromium-{test}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&folder);
            std::fs::create_dir_all(&folder).unwrap();
            Folder(folder)
        }

        fn names(&self) -> Vec<String> {
            let mut names: Vec<_> = std::fs::read_dir(&self.0).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
            names.sort();
            names
        }

        fn connect(&self) -> UnixStream {
            UnixStream::connect(std::fs::read_link(self.0.join(SOCKET)).unwrap()).unwrap()
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// A process that has Chromium's lock as a KarUI has it. It is killed when dropped.
    struct OtherKarui(std::process::Child);

    impl OtherKarui {
        fn start(user_data: &Path, name: &str) -> OtherKarui {
            let folder = user_data.join(format!("{FOLDER_PREFIX}{name}"));
            std::fs::create_dir(&folder).unwrap();
            let socket = folder.join(SOCKET);
            let listener = OwnedFd::from(UnixListener::bind(&socket).unwrap());
            let process = std::process::Command::new("sleep").arg("600").stdin(listener).spawn().unwrap();
            for (link, target) in [(LOCK, PathBuf::from(format!("host-{}", process.id()))), (SOCKET, socket)] {
                let _ = std::fs::remove_file(user_data.join(link));
                symlink(target, user_data.join(link)).unwrap();
            }
            OtherKarui(process)
        }
    }

    impl Drop for OtherKarui {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    fn send(mut client: &UnixStream, message: &[u8]) {
        client.write_all(message).unwrap();
        client.shutdown(Shutdown::Write).unwrap();
    }

    fn reply(mut client: UnixStream) -> String {
        client.set_read_timeout(Some(Duration::from_secs(60))).unwrap();
        let mut reply = String::new();
        client.read_to_string(&mut reply).unwrap();
        reply
    }

    #[test]
    fn messages_are_parsed_as_electron_sends_them() {
        let parsed = |message: &[u8]| parse(message).map(|text| serde_json::from_str::<serde_json::Value>(&text).unwrap());
        let expected = |argv: &[&str]| Some(serde_json::json!({ "argv": argv, "cwd": "/a b", "additionalData": {} }));
        assert_eq!(parsed(b"START\0/a b\x002\0hml\0nxm://x"), expected(&["hml", "nxm://x"]));
        assert_eq!(parsed(b"START\0/a b\x003\0hml\0--xdg-activation-token=t\0\x005\0\xff\0x\0y"), expected(&["hml", ""]));
        assert_eq!(parsed(b"START\0/a b\x001\0\xff"), expected(&["\u{fffd}"]));
        for wrong in [&b""[..], b"START", b"START\0/", b"STOP\0/\x001\0x", b"START\0/\x003\0x\0y", b"START\0/\0-1\0x", b"START\0/\x0099999999999999999999\0x"] {
            assert_eq!(parsed(wrong), None, "{wrong:?}");
        }
    }

    #[test]
    fn another_process_s_links_are_left_alone() {
        let folder = Folder::new("others");
        let path = folder.0.join(LOCK);
        symlink("live-1", &path).unwrap();
        remove(&folder.0, LOCK, Path::new("mine-2"));
        assert!(is_link_to(&path, Path::new("live-1")));
        // It was `stale-3` when it was looked at.
        assert!(!swap(&folder.0, LOCK, Path::new("stale-3"), Path::new("mine-2")).unwrap());
        assert!(is_link_to(&path, Path::new("live-1")));
        assert!(swap(&folder.0, LOCK, Path::new("live-1"), Path::new("mine-2")).unwrap());
        assert!(is_link_to(&path, Path::new("mine-2")));
        remove(&folder.0, LOCK, Path::new("mine-2"));
        assert!(folder.names().is_empty(), "{:?}", folder.names());
    }

    #[tokio::test]
    async fn only_the_app_s_own_thread_answers() {
        let _one = lock(&ONE_AT_A_TIME);
        let folder = Folder::new("answers");
        let held = acquire(&folder.0).unwrap().unwrap();
        assert_eq!(folder.names(), [COOKIE, LOCK, SOCKET]);
        let mode = std::fs::metadata(&held.folder).unwrap().permissions();
        assert_eq!(std::os::unix::fs::PermissionsExt::mode(&mode) & 0o777, 0o700);
        assert_eq!(holder(&folder.0), Some(Holder { pid: std::process::id(), is_karui: true, is_seen: true }));

        let client = folder.connect();
        send(&client, b"START\0/\x001\0hml");
        // Another that says nothing keeps nobody waiting.
        let silent = folder.connect();
        while lock(&held.inbox).messages.is_empty() {
            tokio::task::yield_now().await;
        }
        client.set_nonblocking(true).unwrap();
        assert_eq!((&client).read(&mut [0]).unwrap_err().kind(), ErrorKind::WouldBlock);
        client.set_nonblocking(false).unwrap();
        assert!(held.next_message().await.unwrap().contains("hml"));
        assert_eq!(reply(client), "ACK");

        drop(silent);
        let nonsense = folder.connect();
        send(&nonsense, b"GET / HTTP/1.1");
        assert_eq!(reply(nonsense), "");
        let long = folder.connect();
        let writing = std::thread::spawn(move || {
            send(&long, &vec![b'x'; MAX_MESSAGE + 1]);
            reply(long)
        });
        assert_eq!(writing.join().unwrap(), "ACK");
        release(false);
        assert!(folder.names().is_empty());
        assert!(held.next_message().await.is_none());
    }

    #[tokio::test]
    async fn clients_of_a_quitting_app_hear_nothing_until_the_links_are_gone() {
        let _one = lock(&ONE_AT_A_TIME);
        let folder = Folder::new("quitting");
        let held = acquire(&folder.0).unwrap().unwrap();
        let early = folder.connect();
        send(&early, b"START\0/\x001\0early");
        while lock(&held.inbox).messages.is_empty() {
            tokio::task::yield_now().await;
        }
        hold_until_exit();
        assert!(held.next_message().await.is_none());
        let late = folder.connect();
        send(&late, b"START\0/\x001\0late");
        let path = folder.0.clone();
        let waiting = [early, late].map(|client| {
            let path = path.clone();
            std::thread::spawn(move || (reply(client), path.join(LOCK).is_symlink()))
        });
        assert_eq!(folder.names(), [COOKIE, LOCK, SOCKET]);
        release(false);
        for client in waiting {
            assert_eq!(client.join().unwrap(), ("SHUTDOWN".to_owned(), false));
        }
        assert!(!held.folder.exists());
    }

    /// No test gets there unless something is wrong.
    const LONG: Duration = Duration::from_secs(60);

    /// The lock, given up by nobody else, with `N` Electrons that wait for its process to end.
    async fn quitting_with<const N: usize>(folder: &Folder) -> (Arc<Lock>, [UnixStream; N]) {
        let held = acquire(&folder.0).unwrap().unwrap();
        let clients = std::array::from_fn(|i| {
            let client = folder.connect();
            send(&client, format!("START\0/\x001\0{i}").as_bytes());
            while lock(&held.inbox).messages.len() <= i {
                std::thread::sleep(Duration::from_millis(1));
            }
            client
        });
        hold_until_exit();
        lock(&HELD).lock = None;
        (held, clients)
    }

    /// Whether nothing was answered, some time after everything that could lead to an answer.
    fn hears_nothing(mut client: &UnixStream) -> bool {
        client.set_read_timeout(Some(Duration::from_millis(50))).unwrap();
        let heard = client.read(&mut [0; 16]);
        client.set_read_timeout(None).unwrap();
        heard.is_err_and(|err| err.kind() == ErrorKind::WouldBlock)
    }

    /// Electron has the lock before the socket. Another one let go in between gives up, and nobody
    /// hears of what it was started with.
    #[tokio::test]
    async fn the_next_launch_is_let_go_when_the_one_before_listens() {
        let _one = lock(&ONE_AT_A_TIME);
        let folder = Folder::new("turns");
        let (held, [first, second, third]) = quitting_with(&folder).await;
        let release = std::thread::spawn(move || held.release_within(LONG, LONG));
        assert_eq!(reply(first), "SHUTDOWN");
        assert!(hears_nothing(&second), "nobody has the lock yet");

        symlink(own_lock(), folder.0.join(LOCK)).unwrap();
        assert!(hears_nothing(&second), "the lock has no socket yet");
        let path = folder.0.join("its-socket");
        symlink(&path, folder.0.join(SOCKET)).unwrap();
        // SAFETY: makes a new descriptor, or fails.
        let socket = unsafe { libc::socket(libc::AF_UNIX, libc::SOCK_STREAM | libc::SOCK_CLOEXEC, 0) };
        assert!(socket >= 0);
        // SAFETY: just made, and nobody else's.
        let socket = unsafe { OwnedFd::from_raw_fd(socket) };
        // SAFETY: all zeros is a valid address of no family.
        let mut address: libc::sockaddr_un = unsafe { std::mem::zeroed() };
        address.sun_family = libc::AF_UNIX as libc::sa_family_t;
        for (to, from) in address.sun_path.iter_mut().zip(path.as_os_str().as_bytes()) {
            *to = *from as libc::c_char;
        }
        // SAFETY: the address is valid for the size given.
        let bound = unsafe { libc::bind(socket.as_raw_fd(), (&raw const address).cast(), size_of_val(&address) as libc::socklen_t) };
        assert_eq!(bound, 0);
        assert!(hears_nothing(&second), "nobody can connect to the socket yet");

        // SAFETY: the descriptor is open.
        assert_eq!(unsafe { libc::listen(socket.as_raw_fd(), 5) }, 0);
        assert_eq!([second, third].map(reply), ["SHUTDOWN"; 2]);
        release.join().unwrap();
        // The new app's socket was not even touched: Electron takes an empty connection for an error.
        let listener = UnixListener::from(socket);
        listener.set_nonblocking(true).unwrap();
        assert_eq!(listener.accept().unwrap_err().kind(), ErrorKind::WouldBlock);
    }

    #[tokio::test]
    async fn a_launch_that_is_gone_or_alone_is_not_waited_for() {
        let _one = lock(&ONE_AT_A_TIME);
        let folder = Folder::new("gone");
        let start = Instant::now();
        let (held, [first, second]) = quitting_with(&folder).await;
        drop(first);
        held.release_within(LONG, LONG);
        assert_eq!(reply(second), "SHUTDOWN");
        let (held, [only]) = quitting_with(&folder).await;
        held.release_within(LONG, LONG);
        assert_eq!(reply(only), "SHUTDOWN");
        assert!(start.elapsed() < LONG / 2);
    }

    /// They could come between the first one's lock and its socket as well.
    #[tokio::test]
    async fn a_launch_heard_only_at_the_end_waits_for_its_turn() {
        let _one = lock(&ONE_AT_A_TIME);
        let folder = Folder::new("late");
        let (held, [queued]) = quitting_with(&folder).await;
        lock(&held.inbox).released = true;
        let late = folder.connect();
        send(&late, b"nothing an Electron says");
        while lock(&held.inbox).messages.len() < 2 {
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(hears_nothing(&late));
        let user_data = folder.0.clone();
        let release = std::thread::spawn(move || held.release_within(LONG, LONG));
        assert_eq!(reply(queued), "SHUTDOWN");
        assert!(hears_nothing(&late), "nobody has the lock yet");

        symlink(own_lock(), user_data.join(LOCK)).unwrap();
        assert!(hears_nothing(&late), "the lock has no socket yet");
        let path = user_data.join("its-socket");
        symlink(&path, user_data.join(SOCKET)).unwrap();
        let _holder = UnixListener::bind(&path).unwrap();
        assert_eq!(reply(late), "SHUTDOWN");
        release.join().unwrap();
    }

    /// One that just started, and was never told anything, can be the first to take the lock.
    #[tokio::test]
    async fn nobody_is_let_go_while_a_stranger_takes_the_lock() {
        let _one = lock(&ONE_AT_A_TIME);
        let folder = Folder::new("stranger");
        let (held, [client]) = quitting_with(&folder).await;
        let path = folder.0.join(LOCK);
        std::fs::remove_file(&path).unwrap();
        symlink("stranger-1", &path).unwrap();
        let release = std::thread::spawn(move || held.release_within(LONG, LONG));
        assert!(hears_nothing(&client));
        std::fs::remove_file(&path).unwrap();
        assert_eq!(reply(client), "SHUTDOWN");
        release.join().unwrap();
    }

    /// As when each of them is killed, or ends at once.
    #[tokio::test]
    async fn launches_that_never_take_the_lock_hold_up_the_others_only_so_long() {
        let _one = lock(&ONE_AT_A_TIME);
        let folder = Folder::new("limits");
        for (each, all) in [(Duration::from_millis(100), LONG), (LONG, Duration::from_millis(100))] {
            let (held, clients) = quitting_with::<3>(&folder).await;
            let start = Instant::now();
            held.release_within(each, all);
            assert!(start.elapsed() >= each.min(all) && start.elapsed() < LONG / 2, "{:?}", start.elapsed());
            assert_eq!(clients.map(reply), ["SHUTDOWN"; 3]);
        }
    }

    #[test]
    fn a_process_that_ends_while_the_launch_decides_is_no_reason_to_refuse() {
        const LIMIT: Duration = Duration::from_millis(200);
        let folder = Folder::new("deciding");
        let endpoint = folder.0.join("KaruiSingleton");
        let mut other = Some(OtherKarui::start(&folder.0, "first"));
        let first = other.as_ref().unwrap().0.id();
        let mut asked = Vec::new();
        // The first one's place is taken by another as it ends, the second one's by nobody.
        let is_free = wait_or_end(&folder.0, &endpoint, LIMIT, |user_data, old| {
            asked.push((old.pid, Instant::now()));
            other = None;
            if old.pid == first {
                other = Some(OtherKarui::start(user_data, "second"));
            }
            false
        });
        assert!(is_free);
        let [(_, before), (second, after)] = asked[..] else { panic!("{asked:?}") };
        assert_ne!(second, first);
        assert!(after - before >= LIMIT, "the second one had only {:?}", after - before);

        let _other = OtherKarui::start(&folder.0, "third");
        assert!(!wait_or_end(&folder.0, &endpoint, LIMIT, |_, _| false), "it is still there");
    }

    #[test]
    fn links_that_were_left_behind_are_replaced() {
        let _one = lock(&ONE_AT_A_TIME);
        let mut ended = std::process::Command::new("true").spawn().unwrap();
        ended.wait().unwrap();
        // The last one runs, and might be an Electron that has not got its socket yet.
        for pid in [ended.id(), std::process::id(), 1] {
            let folder = Folder::new("stale");
            symlink(format!("host-{pid}"), folder.0.join(LOCK)).unwrap();
            symlink("/nonexistent/SingletonSocket", folder.0.join(SOCKET)).unwrap();
            symlink("1", folder.0.join(COOKIE)).unwrap();
            let start = Instant::now();
            let held = acquire(&folder.0).unwrap().unwrap();
            assert!(pid != 1 || start.elapsed() > STARTING / 2);
            assert_eq!(folder.names(), [COOKIE, LOCK, SOCKET]);
            assert!(held.links.iter().all(|(name, target)| is_link_to(&folder.0.join(name), target)));
            release(false);
            assert!(folder.names().is_empty());
        }
    }
}
