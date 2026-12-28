//! Child processes for `node:child_process`, on `tokio::process`, following libuv's
//! `uv_spawn`/`uv_process_kill` and Node's `spawn_sync`.
//!
//! Ops:
//! - `childSpawn(options)` -> `{ pid, rid, stdin?, stdout?, stderr? }`, the last three being
//!   `ioRead`/`ioWrite` stream rids (src/ops/io.rs) for the `'pipe'` slots. `options` is what
//!   Node's `normalizeSpawnArguments` makes: `{ file, args, cwd, env, stdio, detached,
//!   windowsHide, windowsVerbatimArguments, uid, gid }`, with `args[0]` being argv0, `env` a list
//!   of `KEY=value` strings, and each `stdio` slot `'pipe'`, `'inherit'`, `'ignore'` or a parent
//!   fd 0..=2. Failing to start throws the system error (`ENOENT`...).
//!   The child is a liveness handle until it exits; `childRef(rid, refed)` refs or unrefs it.
//! - `childWait(rid)` resolves to `{ code, signal }` when the child exits: the exit code, or
//!   null and the signal's name. It is weak: the child's handle keeps the loop alive instead.
//!   Once it settles, the child's rid is closed.
//! - `childKill(rid, signal)` sends signal number `signal`. On Windows, as in libuv, SIGTERM,
//!   SIGKILL, SIGINT and SIGQUIT terminate the process (exit code 1), which is then reported as
//!   killed by that signal; 0 checks that it is alive; other signals are `ENOSYS`. A child that
//!   has exited is `ESRCH`.
//! - `childSpawnSync(options)`, with also `input`, `timeout`, `killSignal` and `maxBuffer`, runs
//!   the child to its end: `{ pid, status, signal, stdout, stderr, error? }`. `stdout`/`stderr`
//!   are null unless piped; `error` is `{ code, errno }` (`ETIMEDOUT`, `ENOBUFS`, or why it could
//!   not start).
//! - `childSignals()` -> `{ SIGHUP: 1, ... }`, the platform's signals as Node lists them in
//!   `os.constants.signals`.

use std::cell::RefCell;
use std::future::{poll_fn, Future};
use std::io::{self, Read, Write};
use std::pin::pin;
use std::process::{Command, ExitStatus, Stdio};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::task::Poll;
use std::time::{Duration, Instant};

use super::io::IoResource;
use super::{HandleId, OpError, OpRegistry, OpState, OpValue};

pub(super) fn register(registry: &mut OpRegistry) {
    registry.sync("childSpawn", child_spawn);
    registry.async_op_weak("childWait", child_wait);
    registry.sync("childKill", child_kill);
    registry.sync("childRef", child_ref);
    registry.sync("childSpawnSync", child_spawn_sync);
    registry.sync("childSignals", child_signals);
}

// --- Signals --------------------------------------------------------------------------------

/// Node's `os.constants.signals`, in its order. Where two names share a number, the first is the
/// one Node reports for it.
#[cfg(unix)]
fn signal_table() -> Vec<(&'static str, i32)> {
    let mut table = vec![
        ("SIGHUP", libc::SIGHUP),
        ("SIGINT", libc::SIGINT),
        ("SIGQUIT", libc::SIGQUIT),
        ("SIGILL", libc::SIGILL),
        ("SIGTRAP", libc::SIGTRAP),
        ("SIGABRT", libc::SIGABRT),
        ("SIGIOT", libc::SIGIOT),
        ("SIGBUS", libc::SIGBUS),
        ("SIGFPE", libc::SIGFPE),
        ("SIGKILL", libc::SIGKILL),
        ("SIGUSR1", libc::SIGUSR1),
        ("SIGSEGV", libc::SIGSEGV),
        ("SIGUSR2", libc::SIGUSR2),
        ("SIGPIPE", libc::SIGPIPE),
        ("SIGALRM", libc::SIGALRM),
        ("SIGTERM", libc::SIGTERM),
        ("SIGCHLD", libc::SIGCHLD),
    ];
    #[cfg(any(target_os = "linux", target_os = "android"))]
    table.push(("SIGSTKFLT", libc::SIGSTKFLT));
    table.extend([
        ("SIGCONT", libc::SIGCONT),
        ("SIGSTOP", libc::SIGSTOP),
        ("SIGTSTP", libc::SIGTSTP),
        ("SIGTTIN", libc::SIGTTIN),
        ("SIGTTOU", libc::SIGTTOU),
        ("SIGURG", libc::SIGURG),
        ("SIGXCPU", libc::SIGXCPU),
        ("SIGXFSZ", libc::SIGXFSZ),
        ("SIGVTALRM", libc::SIGVTALRM),
        ("SIGPROF", libc::SIGPROF),
        ("SIGWINCH", libc::SIGWINCH),
        ("SIGIO", libc::SIGIO),
    ]);
    #[cfg(any(target_os = "linux", target_os = "android"))]
    table.extend([("SIGPOLL", libc::SIGPOLL), ("SIGPWR", libc::SIGPWR)]);
    table.push(("SIGSYS", libc::SIGSYS));
    table
}

#[cfg(windows)]
fn signal_table() -> Vec<(&'static str, i32)> {
    vec![
        ("SIGHUP", 1),
        ("SIGINT", 2),
        ("SIGQUIT", 3),
        ("SIGILL", 4),
        ("SIGABRT", 22),
        ("SIGFPE", 8),
        ("SIGKILL", 9),
        ("SIGSEGV", 11),
        ("SIGTERM", 15),
        ("SIGBREAK", 21),
        ("SIGWINCH", 28),
    ]
}

/// Node's name for signal `signo` (its `signo_string`).
fn signal_name(signo: i32) -> String {
    signal_table()
        .into_iter()
        .find(|(_, n)| *n == signo)
        .map(|(name, _)| name.to_owned())
        .unwrap_or_else(|| format!("SIG{signo}"))
}

fn child_signals(_: &mut OpState, _: Vec<OpValue>) -> Result<OpValue, OpError> {
    Ok(OpValue::Object(
        signal_table()
            .into_iter()
            .map(|(name, n)| (name.to_owned(), OpValue::Number(n.into())))
            .collect(),
    ))
}

// --- Options --------------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq)]
enum Slot {
    Pipe,
    Inherit,
    Ignore,
    /// One of the parent's own stdin, stdout or stderr.
    Parent(u8),
}

struct SpawnOptions {
    file: String,
    /// `args[0]` is argv0.
    args: Vec<String>,
    cwd: Option<String>,
    env: Option<Vec<(String, String)>>,
    stdio: [Slot; 3],
    detached: bool,
    #[cfg_attr(not(windows), allow(dead_code))]
    windows_hide: bool,
    #[cfg_attr(not(windows), allow(dead_code))]
    verbatim: bool,
    uid: Option<u32>,
    gid: Option<u32>,
}

fn invalid(message: impl Into<String>) -> OpError {
    OpError::with_code("ERR_INVALID_ARG_VALUE", message)
}

fn field<'a>(fields: &'a [(String, OpValue)], name: &str) -> Option<&'a OpValue> {
    fields
        .iter()
        .find(|(k, _)| k == name)
        .map(|(_, v)| v)
        .filter(|v| !matches!(v, OpValue::Undefined | OpValue::Null))
}

fn string_list(value: Option<&OpValue>, name: &str) -> Result<Vec<String>, OpError> {
    match value {
        None => Ok(Vec::new()),
        Some(OpValue::Array(items)) => items
            .iter()
            .map(|v| match v {
                OpValue::String(s) => Ok(s.clone()),
                _ => Err(invalid(format!("options.{name} must hold strings"))),
            })
            .collect(),
        Some(_) => Err(invalid(format!("options.{name} must be an array"))),
    }
}

fn flag(fields: &[(String, OpValue)], name: &str) -> bool {
    matches!(field(fields, name), Some(OpValue::Bool(true)))
}

fn id_field(fields: &[(String, OpValue)], name: &str) -> Result<Option<u32>, OpError> {
    match field(fields, name) {
        None => Ok(None),
        Some(OpValue::Number(n)) if n.fract() == 0.0 && *n >= i32::MIN as f64 => {
            Ok(Some(*n as i32 as u32))
        }
        Some(_) => Err(invalid(format!("options.{name} must be an integer"))),
    }
}

/// An op argument object's fields.
type Fields = [(String, OpValue)];

fn parse_options<'a>(state: &OpState, args: &'a [OpValue]) -> Result<(SpawnOptions, &'a Fields), OpError> {
    let Some(OpValue::Object(fields)) = args.first() else {
        return Err(invalid("The \"options\" argument must be an object"));
    };
    let Some(OpValue::String(file)) = field(fields, "file") else {
        return Err(invalid("options.file must be a string"));
    };
    let env = match field(fields, "env") {
        None => None,
        Some(value) => Some(
            string_list(Some(value), "env")?
                .into_iter()
                .map(split_env_pair)
                .collect(),
        ),
    };
    let mut stdio = [Slot::Pipe; 3];
    if let Some(OpValue::Array(slots)) = field(fields, "stdio") {
        for (i, slot) in slots.iter().take(3).enumerate() {
            stdio[i] = match slot {
                OpValue::String(s) if s == "pipe" || s == "overlapped" => Slot::Pipe,
                OpValue::String(s) if s == "inherit" => Slot::Inherit,
                OpValue::String(s) if s == "ignore" => Slot::Ignore,
                OpValue::Number(n) if (0.0..=2.0).contains(n) && n.fract() == 0.0 => {
                    Slot::Parent(*n as u8)
                }
                _ => return Err(invalid(format!("unsupported stdio[{i}]"))),
            };
        }
    }
    let options = SpawnOptions {
        file: file.clone(),
        args: string_list(field(fields, "args"), "args")?,
        cwd: match field(fields, "cwd") {
            Some(OpValue::String(s)) => Some(s.clone()),
            _ => None,
        },
        env,
        stdio,
        detached: flag(fields, "detached"),
        windows_hide: flag(fields, "windowsHide") || state.options.hides_consoles(),
        verbatim: flag(fields, "windowsVerbatimArguments"),
        uid: id_field(fields, "uid")?,
        gid: id_field(fields, "gid")?,
    };
    Ok((options, fields))
}

/// `KEY=value` as (key, value). A Windows variable can start with `=` (`=C:=C:\\x`), so the
/// split is at the first `=` after the first character.
fn split_env_pair(pair: String) -> (String, String) {
    match pair.char_indices().skip(1).find(|(_, c)| *c == '=') {
        Some((i, _)) => (pair[..i].to_owned(), pair[i + 1..].to_owned()),
        None => (pair, String::new()),
    }
}

/// The parent's stdin, stdout or stderr, duplicated for a child.
fn parent_stdio(fd: u8) -> io::Result<Stdio> {
    #[cfg(unix)]
    {
        use std::os::fd::AsFd;
        let owned = match fd {
            0 => io::stdin().as_fd().try_clone_to_owned(),
            1 => io::stdout().as_fd().try_clone_to_owned(),
            _ => io::stderr().as_fd().try_clone_to_owned(),
        }?;
        Ok(Stdio::from(owned))
    }
    #[cfg(windows)]
    {
        use std::os::windows::io::AsHandle;
        let owned = match fd {
            0 => io::stdin().as_handle().try_clone_to_owned(),
            1 => io::stdout().as_handle().try_clone_to_owned(),
            _ => io::stderr().as_handle().try_clone_to_owned(),
        }?;
        Ok(Stdio::from(owned))
    }
}

/// The variables libuv passes on from the parent when the given environment lacks them, because
/// Windows programs need them (`required_vars` in libuv's process.c).
#[cfg(windows)]
const WINDOWS_REQUIRED_VARS: [&str; 11] = [
    "HOMEDRIVE",
    "HOMEPATH",
    "LOGONSERVER",
    "PATH",
    "SYSTEMDRIVE",
    "SYSTEMROOT",
    "TEMP",
    "USERDOMAIN",
    "USERNAME",
    "USERPROFILE",
    "WINDIR",
];

/// Whether Windows would run `file` as a batch file, which Node refuses without a shell
/// (CVE-2024-27980): its extension, less trailing dots and spaces, is `.bat` or `.cmd`.
#[cfg(windows)]
fn is_batch_file(file: &str) -> bool {
    let trimmed = file.trim_end_matches([' ', '.']).to_ascii_lowercase();
    trimmed.ends_with(".bat") || trimmed.ends_with(".cmd")
}

/// Windows' flags for whether a child gets a console, as libuv sets them.
#[cfg(windows)]
fn console_flags(hide: bool, detached: bool, stdio: &[Slot; 3]) -> u32 {
    use windows_sys::Win32::System::Threading::{CREATE_NEW_PROCESS_GROUP, CREATE_NO_WINDOW, DETACHED_PROCESS};
    let mut flags = 0;
    // A child that is given a stream of ours may need the console it leads to.
    if hide && !stdio.iter().any(|slot| matches!(slot, Slot::Inherit | Slot::Parent(_))) {
        flags |= CREATE_NO_WINDOW;
    }
    if detached {
        flags |= DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP;
    }
    flags
}

fn build_command(options: &SpawnOptions) -> Result<Command, OpError> {
    build_command_with(options, &|k| std::env::var(k).ok())
}

/// `build_command` with the host environment passed in (for the GPU-pin scrub).
fn build_command_with(
    options: &SpawnOptions,
    get: &dyn Fn(&str) -> Option<String>,
) -> Result<Command, OpError> {
    #[cfg(windows)]
    if is_batch_file(&options.file) {
        return Err(OpError::sys("EINVAL", "spawn"));
    }
    // libuv on Windows rejects an empty argv (not even argv0) with EINVAL, synchronously.
    #[cfg(windows)]
    if options.args.is_empty() {
        return Err(OpError::sys("EINVAL", "spawn"));
    }
    let mut command = Command::new(&options.file);
    let args = options.args.get(1..).unwrap_or_default();
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        if options.verbatim {
            for arg in args {
                command.raw_arg(arg);
            }
        } else {
            command.args(args);
        }
        command.creation_flags(console_flags(options.windows_hide, options.detached, &options.stdio));
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.args(args);
        if let Some(argv0) = options.args.first() {
            command.arg0(argv0);
        }
        if let Some(uid) = options.uid {
            command.uid(uid);
        }
        if let Some(gid) = options.gid {
            command.gid(gid);
        }
        if options.detached {
            // SAFETY: setsid is async-signal-safe, as code between fork and exec must be.
            unsafe {
                command.pre_exec(|| {
                    if libc::setsid() == -1 {
                        return Err(io::Error::last_os_error());
                    }
                    Ok(())
                });
            }
        }
    }
    #[cfg(not(unix))]
    let _ = (options.uid, options.gid, options.args.first());
    if let Some(cwd) = &options.cwd {
        command.current_dir(cwd);
    }
    if let Some(env) = &options.env {
        command.env_clear();
        command.envs(env.iter().map(|(k, v)| (k, v)));
        #[cfg(windows)]
        for name in WINDOWS_REQUIRED_VARS {
            let given = env.iter().any(|(k, _)| k.eq_ignore_ascii_case(name));
            if let (false, Some(value)) = (given, std::env::var_os(name)) {
                command.env(name, value);
            }
        }
    }
    // The host's GPU pin is for the host alone: a game started with it would be stuck on
    // KarUI's GPU. Applied after `envs`, so an explicit `env: { ...process.env }` is scrubbed too.
    scrub_gpu_pin(&mut command, get);
    for (i, slot) in options.stdio.iter().enumerate() {
        let stdio = match slot {
            Slot::Pipe => Stdio::piped(),
            Slot::Inherit => Stdio::inherit(),
            Slot::Ignore => Stdio::null(),
            Slot::Parent(fd) => {
                parent_stdio(*fd).map_err(|e| OpError::from_io(&e, "spawn", None))?
            }
        };
        match i {
            0 => command.stdin(stdio),
            1 => command.stdout(stdio),
            _ => command.stderr(stdio),
        };
    }
    Ok(command)
}

/// Removes the host's GPU-pin variables from a command's environment. Anything the host starts
/// (children, `xdg-open`) goes through this.
pub fn scrub_gpu_pin(command: &mut Command, get: &dyn Fn(&str) -> Option<String>) {
    for name in child_env_scrub(get) {
        command.env_remove(name);
    }
}

/// Variables the host sets for its own GPU handling that children must not inherit.
pub const CHILD_ENV_SCRUB: &[&str] = &[
    "VK_LOADER_DRIVERS_SELECT",
    "KARUI_GPU_PINNED",
    "KARUI_GPU_UNPINNED",
    "GPUI_ADAPTER_HINT_FILE",
    "GPUI_PIPELINE_CACHE_DIR",
];

/// The names to remove from a child's environment: the whole list when the host pinned the GPU
/// (`KARUI_GPU_PINNED=1`, so `VK_LOADER_DRIVERS_SELECT` is ours); otherwise the list without
/// `VK_LOADER_DRIVERS_SELECT`, which is then the user's own and children keep it.
pub fn child_env_scrub(get: &dyn Fn(&str) -> Option<String>) -> Vec<&'static str> {
    let pinned = get("KARUI_GPU_PINNED").as_deref() == Some("1");
    CHILD_ENV_SCRUB
        .iter()
        .copied()
        .filter(|name| pinned || *name != "VK_LOADER_DRIVERS_SELECT")
        .collect()
}

fn spawn_error(err: &io::Error) -> OpError {
    OpError::from_io(err, "spawn", None)
}

// --- Async children -------------------------------------------------------------------------

struct ChildState {
    child: tokio::process::Child,
    pid: u32,
    handle: HandleId,
    /// Set once the child has been reaped.
    exited: Option<ExitStatus>,
    /// The signal a successful `childKill` sent (Windows reports the exit as that signal).
    #[cfg_attr(not(windows), allow(dead_code))]
    killed_by: Option<i32>,
}

#[derive(Clone)]
struct ChildResource(Rc<RefCell<ChildState>>);

fn child_spawn(state: &mut OpState, args: Vec<OpValue>) -> Result<OpValue, OpError> {
    let (options, _) = parse_options(state, &args)?;
    let command = build_command(&options)?;
    let mut child = tokio::process::Command::from(command)
        .spawn()
        .map_err(|e| spawn_error(&e))?;
    let pid = child.id().unwrap_or(0);
    let mut out = vec![("pid".to_owned(), OpValue::Number(pid.into()))];
    let mut pipes = Vec::new();
    if let Some(stdin) = child.stdin.take() {
        pipes.push(("stdin", state.resources.add(IoResource::writer(stdin))));
    }
    if let Some(stdout) = child.stdout.take() {
        pipes.push(("stdout", state.resources.add(IoResource::reader(stdout))));
    }
    if let Some(stderr) = child.stderr.take() {
        pipes.push(("stderr", state.resources.add(IoResource::reader(stderr))));
    }
    let handle = state.ref_handle();
    let rid = state
        .resources
        .add(ChildResource(Rc::new(RefCell::new(ChildState {
            child,
            pid,
            handle,
            exited: None,
            killed_by: None,
        }))));
    out.push(("rid".to_owned(), OpValue::Number(rid.into())));
    for (name, rid) in pipes {
        out.push((name.to_owned(), OpValue::Number(rid.into())));
    }
    Ok(OpValue::Object(out))
}

fn child_of(state: &mut OpState, args: &[OpValue]) -> Result<ChildResource, OpError> {
    super::resource_of(state, args, "child")
}

/// `{ code, signal }` for an exit status, as Node's `onexit` sees it.
fn exit_value(status: ExitStatus, killed_by: Option<i32>) -> OpValue {
    let (code, signal) = exit_parts(status, killed_by);
    OpValue::Object(vec![
        (
            "code".to_owned(),
            code.map_or(OpValue::Null, OpValue::Number),
        ),
        (
            "signal".to_owned(),
            signal.map_or(OpValue::Null, OpValue::String),
        ),
    ])
}

fn exit_parts(status: ExitStatus, killed_by: Option<i32>) -> (Option<f64>, Option<String>) {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        let _ = killed_by;
        match status.signal() {
            Some(signo) => (None, Some(signal_name(signo))),
            None => (status.code().map(f64::from), None),
        }
    }
    #[cfg(windows)]
    {
        match killed_by {
            Some(signo) => (None, Some(signal_name(signo))),
            // An exit code is a DWORD, which libuv reports unsigned.
            None => (status.code().map(|c| f64::from(c as u32)), None),
        }
    }
}

fn child_wait(
    state: Rc<RefCell<OpState>>,
    args: Vec<OpValue>,
) -> super::LocalBoxFuture<'static, Result<OpValue, OpError>> {
    let child = child_of(&mut state.borrow_mut(), &args);
    Box::pin(async move {
        let ChildResource(child) = child?;
        // Borrowed only inside each poll, so `childKill` can reach the child meanwhile. Tokio's
        // `Child::wait` is cancel safe, so a new one each poll is fine.
        let status = poll_fn(|cx| {
            let mut c = child.borrow_mut();
            if let Some(status) = c.exited {
                return Poll::Ready(Ok(status));
            }
            let result = pin!(c.child.wait()).poll(cx);
            if let Poll::Ready(Ok(status)) = result {
                c.exited = Some(status);
            }
            result
        })
        .await;
        // The child is done with: its handle and resource go, whatever the outcome.
        let c = child.borrow();
        let mut st = state.borrow_mut();
        st.release(c.handle);
        if let Some(rid) = super::rid_arg(&args) {
            st.resources.close(rid);
        }
        let status = status.map_err(|e| OpError::from_io(&e, "wait", None))?;
        Ok(exit_value(status, c.killed_by))
    })
}

fn signal_arg(args: &[OpValue]) -> Result<i32, OpError> {
    match args.get(1) {
        Some(OpValue::Number(n)) if n.fract() == 0.0 && n.abs() < 1e6 => Ok(*n as i32),
        _ => Err(invalid("The \"signal\" argument must be a signal number")),
    }
}

fn child_kill(state: &mut OpState, args: Vec<OpValue>) -> Result<OpValue, OpError> {
    let ChildResource(child) = child_of(state, &args)?;
    let signo = signal_arg(&args)?;
    let mut c = child.borrow_mut();
    if c.exited.is_some() {
        return Err(OpError::sys("ESRCH", "kill"));
    }
    kill_process(&mut c, signo)?;
    Ok(OpValue::Undefined)
}

#[cfg(unix)]
fn kill_process(c: &mut ChildState, signo: i32) -> Result<(), OpError> {
    // Not yet reaped (`exited` is unset), so the pid is still this child's, even if it is a
    // zombie.
    // SAFETY: kill has no memory effects.
    if unsafe { libc::kill(c.pid as libc::pid_t, signo) } == -1 {
        return Err(OpError::from_io(&io::Error::last_os_error(), "kill", None));
    }
    Ok(())
}

#[cfg(windows)]
fn kill_process(c: &mut ChildState, signo: i32) -> Result<(), OpError> {
    use windows_sys::Win32::Foundation::{ERROR_ACCESS_DENIED, STILL_ACTIVE};
    use windows_sys::Win32::System::Threading::{GetExitCodeProcess, TerminateProcess};
    // libuv's NSIG on Windows.
    const NSIG: i32 = 23;
    const SIGINT: i32 = 2;
    const SIGQUIT: i32 = 3;
    const SIGKILL: i32 = 9;
    const SIGTERM: i32 = 15;
    if !(0..NSIG).contains(&signo) {
        return Err(OpError::sys("EINVAL", "kill"));
    }
    let Some(handle) = c.child.raw_handle() else {
        return Err(OpError::sys("ESRCH", "kill"));
    };
    let alive = || {
        let mut status = 0u32;
        // SAFETY: `handle` is the child's process handle, owned by `c.child`.
        let ok = unsafe { GetExitCodeProcess(handle as _, &mut status) } != 0;
        ok.then_some(status == STILL_ACTIVE as u32)
    };
    match signo {
        SIGQUIT | SIGTERM | SIGKILL | SIGINT => {
            // SAFETY: as above.
            if unsafe { TerminateProcess(handle as _, 1) } != 0 {
                c.killed_by = Some(signo);
                return Ok(());
            }
            let err = io::Error::last_os_error();
            if err.raw_os_error() == Some(ERROR_ACCESS_DENIED as i32) && alive() == Some(false) {
                return Err(OpError::sys("ESRCH", "kill"));
            }
            Err(OpError::from_io(&err, "kill", None))
        }
        0 => match alive() {
            Some(true) => Ok(()),
            Some(false) => Err(OpError::sys("ESRCH", "kill")),
            None => Err(OpError::from_io(&io::Error::last_os_error(), "kill", None)),
        },
        _ => Err(OpError::sys("ENOSYS", "kill")),
    }
}

fn child_ref(state: &mut OpState, args: Vec<OpValue>) -> Result<OpValue, OpError> {
    let ChildResource(child) = child_of(state, &args)?;
    let handle = child.borrow().handle;
    super::set_handle_ref(state, handle, &args);
    Ok(OpValue::Undefined)
}

// --- spawnSync ------------------------------------------------------------------------------

/// The parent's end of a sync child's output pipe.
#[cfg(unix)]
trait PipeEnd: Read + Send + std::os::fd::AsRawFd + 'static {}
#[cfg(unix)]
impl<T: Read + Send + std::os::fd::AsRawFd + 'static> PipeEnd for T {}
#[cfg(windows)]
trait PipeEnd: Read + Send + std::os::windows::io::AsRawHandle + 'static {}
#[cfg(windows)]
impl<T: Read + Send + std::os::windows::io::AsRawHandle + 'static> PipeEnd for T {}

/// Whether a read from `pipe` would not block (data, EOF or an error), waiting up to about
/// 10 ms for it.
#[cfg(unix)]
fn readable(pipe: &impl PipeEnd) -> bool {
    let mut poll = libc::pollfd {
        fd: pipe.as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    };
    // SAFETY: one valid pollfd; the descriptor is open for as long as `pipe` is.
    let ready = unsafe { libc::poll(&mut poll, 1, 10) };
    ready > 0 || (ready < 0 && io::Error::last_os_error().kind() != io::ErrorKind::Interrupted)
}

#[cfg(windows)]
fn readable(pipe: &impl PipeEnd) -> bool {
    use windows_sys::Win32::System::Pipes::PeekNamedPipe;
    let mut available = 0u32;
    // SAFETY: the handle is open for as long as `pipe` is; only the byte count is written.
    let ok = unsafe {
        PeekNamedPipe(
            pipe.as_raw_handle() as _,
            std::ptr::null_mut(),
            0,
            std::ptr::null_mut(),
            &mut available,
            std::ptr::null_mut(),
        )
    };
    // A failed peek (the other end closed) is EOF, which the read then reports.
    if ok == 0 || available > 0 {
        return true;
    }
    std::thread::sleep(Duration::from_millis(5));
    false
}

/// A piped output of a sync child, read on its own thread. Reading stops at EOF; after `max`
/// bytes, keeping those and setting `overflow`; or soon after `stop` is set. The pipe is closed
/// when it stops, as Node's `SyncProcessRunner` closes the stdio pipes when it kills the child,
/// so a grandchild that holds the other end cannot keep us waiting.
fn collect(
    mut pipe: impl PipeEnd,
    max: usize,
    overflow: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
) -> std::thread::JoinHandle<Vec<u8>> {
    std::thread::spawn(move || {
        let mut data = Vec::new();
        let mut chunk = [0u8; 65536];
        loop {
            if stop.load(Ordering::SeqCst) {
                return data;
            }
            if !readable(&pipe) {
                continue;
            }
            match pipe.read(&mut chunk) {
                Ok(0) => return data,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(_) => return data,
                Ok(n) if data.len() + n > max => {
                    data.extend_from_slice(&chunk[..max - data.len()]);
                    overflow.store(true, Ordering::SeqCst);
                    return data;
                }
                Ok(n) => data.extend_from_slice(&chunk[..n]),
            }
        }
    })
}

/// Whether a helper thread, if there is one, has ended.
fn finished<T>(thread: &Option<std::thread::JoinHandle<T>>) -> bool {
    thread.as_ref().is_none_or(|t| t.is_finished())
}

fn number_field(fields: &[(String, OpValue)], name: &str) -> Option<f64> {
    match field(fields, name) {
        Some(OpValue::Number(n)) => Some(*n),
        _ => None,
    }
}

fn child_spawn_sync(state: &mut OpState, args: Vec<OpValue>) -> Result<OpValue, OpError> {
    let (options, fields) = parse_options(state, &args)?;
    let input = match field(fields, "input") {
        Some(OpValue::Bytes(b)) => b.clone(),
        Some(OpValue::String(s)) => s.clone().into_bytes(),
        _ => Vec::new(),
    };
    let timeout = number_field(fields, "timeout")
        .filter(|t| *t > 0.0)
        .map(|t| Duration::from_secs_f64(t / 1000.0));
    let max_buffer = number_field(fields, "maxBuffer")
        .filter(|m| m.is_finite() && *m >= 0.0)
        .map_or(usize::MAX, |m| m as usize);
    let kill_signal = match number_field(fields, "killSignal") {
        Some(n) => n as i32,
        None => signal_by_name("SIGTERM"),
    };

    let mut result = vec![];
    let spawned = build_command(&options).and_then(|mut c| c.spawn().map_err(|e| spawn_error(&e)));
    let mut child = match spawned {
        Ok(child) => child,
        Err(err) => {
            result.push(("pid".to_owned(), OpValue::Number(0.0)));
            result.push(("status".to_owned(), OpValue::Null));
            result.push(("signal".to_owned(), OpValue::Null));
            result.push(("error".to_owned(), error_value(&err)));
            return Ok(OpValue::Object(result));
        }
    };
    result.push(("pid".to_owned(), OpValue::Number(child.id().into())));
    let writer = child.stdin.take().map(|mut stdin| {
        std::thread::spawn(move || {
            let _ = stdin.write_all(&input);
        })
    });
    let overflow = Arc::new(AtomicBool::new(false));
    let stop = Arc::new(AtomicBool::new(false));
    let stdout = child
        .stdout
        .take()
        .map(|p| collect(p, max_buffer, overflow.clone(), stop.clone()));
    let stderr = child
        .stderr
        .take()
        .map(|p| collect(p, max_buffer, overflow.clone(), stop.clone()));

    // Runs until the child has exited and its stdio pipes have closed, as Node's
    // `SyncProcessRunner` does, with the timeout in force the whole time: a grandchild that
    // inherited a pipe keeps it open after the child exits. std has no wait with a timeout, so
    // this polls.
    let started = Instant::now();
    let mut error = None;
    let mut killed_by = None;
    let mut status = None;
    let mut pause = Duration::from_micros(100);
    loop {
        if status.is_none() {
            match child.try_wait() {
                Ok(exited) => status = exited,
                Err(e) => {
                    error = Some(OpError::from_io(&e, "waitpid", None));
                    stop.store(true, Ordering::SeqCst);
                    break;
                }
            }
        }
        if status.is_some() && finished(&stdout) && finished(&stderr) && finished(&writer) {
            break;
        }
        let code = if overflow.load(Ordering::SeqCst) {
            Some("ENOBUFS")
        } else if timeout.is_some_and(|t| started.elapsed() >= t) {
            Some("ETIMEDOUT")
        } else {
            None
        };
        if let Some(code) = code {
            error = Some(OpError::sys(code, "spawnSync"));
            // As Node's Kill(): no signal for a child that has already exited.
            if status.is_none() {
                if sync_kill(&mut child, kill_signal) {
                    killed_by = Some(kill_signal);
                }
                status = child.wait().ok();
            }
            stop.store(true, Ordering::SeqCst);
            break;
        }
        std::thread::sleep(pause);
        pause = (pause * 2).min(Duration::from_millis(5));
    }
    // A writer still blocked on a pipe that a grandchild holds is left to end when that pipe
    // breaks; it owns nothing else.
    if let Some(writer) = writer {
        if !stop.load(Ordering::SeqCst) || writer.is_finished() {
            let _ = writer.join();
        }
    }
    let join = |h: Option<std::thread::JoinHandle<Vec<u8>>>| {
        h.map_or(OpValue::Null, |h| {
            OpValue::Bytes(h.join().unwrap_or_default())
        })
    };
    let (stdout, stderr) = (join(stdout), join(stderr));
    if error.is_none() && overflow.load(Ordering::SeqCst) {
        error = Some(OpError::sys("ENOBUFS", "spawnSync"));
    }
    let (code, signal) = status.map_or((None, None), |s| exit_parts(s, killed_by));
    result.push((
        "status".to_owned(),
        code.map_or(OpValue::Null, OpValue::Number),
    ));
    result.push((
        "signal".to_owned(),
        signal.map_or(OpValue::Null, OpValue::String),
    ));
    result.push(("stdout".to_owned(), stdout));
    result.push(("stderr".to_owned(), stderr));
    if let Some(err) = error {
        result.push(("error".to_owned(), error_value(&err)));
    }
    Ok(OpValue::Object(result))
}

fn signal_by_name(name: &str) -> i32 {
    signal_table()
        .into_iter()
        .find(|(n, _)| *n == name)
        .map_or(15, |(_, n)| n)
}

/// Sends `signo` to a sync child; whether it was sent.
fn sync_kill(child: &mut std::process::Child, signo: i32) -> bool {
    #[cfg(unix)]
    {
        // SAFETY: kill has no memory effects; the child is not yet reaped.
        unsafe { libc::kill(child.id() as libc::pid_t, signo) == 0 }
    }
    #[cfg(windows)]
    {
        let _ = signo;
        child.kill().is_ok()
    }
}

fn error_value(err: &OpError) -> OpValue {
    let mut fields = vec![];
    if let Some(code) = &err.code {
        fields.push(("code".to_owned(), OpValue::String(code.clone())));
    }
    if let Some(errno) = err.errno {
        fields.push(("errno".to_owned(), OpValue::Number(errno.into())));
    }
    fields.push(("message".to_owned(), OpValue::String(err.message.clone())));
    OpValue::Object(fields)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn env_pairs_split_at_the_first_equals_after_the_first_char() {
        let split = |s: &str| split_env_pair(s.to_owned());
        assert_eq!(split("A=b=c"), ("A".into(), "b=c".into()));
        assert_eq!(split("=C:=C:\\x"), ("=C:".into(), "C:\\x".into()));
        assert_eq!(split("EMPTY="), ("EMPTY".into(), "".into()));
    }

    #[test]
    fn signal_names_are_nodes() {
        assert_eq!(signal_name(signal_by_name("SIGTERM")), "SIGTERM");
        assert_eq!(signal_name(signal_by_name("SIGKILL")), "SIGKILL");
        #[cfg(target_os = "linux")]
        {
            assert_eq!(signal_name(6), "SIGABRT", "not SIGIOT");
            assert_eq!(signal_name(29), "SIGIO", "not SIGPOLL");
        }
    }

    /// A child never inherits the host's GPU pin, not even through an explicit `env`.
    #[cfg(unix)]
    #[test]
    fn children_do_not_get_the_gpu_pin() {
        let host = |k: &str| (k == "KARUI_GPU_PINNED").then(|| "1".to_owned());
        let options = SpawnOptions {
            file: "sh".into(),
            args: vec!["sh".into(), "-c".into(), "echo \"[${VK_LOADER_DRIVERS_SELECT-}][${KARUI_GPU_PINNED-}][$KEEP]\"".into()],
            cwd: None,
            env: Some(vec![
                ("VK_LOADER_DRIVERS_SELECT".into(), "*nvidia*".into()),
                ("KARUI_GPU_PINNED".into(), "1".into()),
                ("KEEP".into(), "yes".into()),
            ]),
            stdio: [Slot::Ignore, Slot::Pipe, Slot::Ignore],
            detached: false,
            windows_hide: false,
            verbatim: false,
            uid: None,
            gid: None,
        };
        let out = build_command_with(&options, &host).unwrap().output().unwrap();
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "[][][yes]");
    }

    /// libuv's rule: a child that has one of the parent's own streams may need its console.
    #[cfg(windows)]
    #[test]
    fn a_console_is_hidden_unless_the_child_gets_a_stream_of_ours() {
        use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;
        let is_hidden = |hide, stdio| console_flags(hide, false, &stdio) & CREATE_NO_WINDOW != 0;
        assert!(is_hidden(true, [Slot::Pipe; 3]));
        assert!(is_hidden(true, [Slot::Ignore, Slot::Pipe, Slot::Ignore]));
        assert!(!is_hidden(true, [Slot::Ignore, Slot::Inherit, Slot::Pipe]));
        assert!(!is_hidden(true, [Slot::Ignore, Slot::Pipe, Slot::Parent(2)]));
        assert!(!is_hidden(false, [Slot::Pipe; 3]));
    }

    #[cfg(windows)]
    #[test]
    fn batch_files_are_recognised_as_windows_does() {
        assert!(is_batch_file("x.cmd"));
        assert!(is_batch_file("C:\\a b\\X.BAT. . "));
        assert!(!is_batch_file("x.exe"));
        assert!(!is_batch_file("cmd"));
    }
}
