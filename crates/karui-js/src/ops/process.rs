//! Process ops for `internal/process.js` and `performance`:
//!
//! - `processInfo()`: `{ pid, ppid, platform, arch, execPath, argv0, args, version, timeOrigin,
//!   tty: [stdin, stdout, stderr] }`, where `args` are the arguments after the script, `version`
//!   is Rustron's, `timeOrigin` the wall-clock time (ms since the epoch) the process started, and
//!   `tty` says which standard streams are terminals;
//! - `processCwd()`, `processChdir(dir)`;
//! - `processHrtime()`: nanoseconds since the process started (monotonic), as a BigInt;
//! - `processRss()`: the resident set size in bytes;
//! - `ttySize(fd)`: `[columns, rows]` of the terminal on fd 1 or 2, or `null`;
//! - `envGet(key)`, `envSet(key, value)`, `envDelete(key)`, `envKeys()`: the live environment.
//!   The OS decides how keys compare (case-insensitively on Windows); `envKeys` lists them in the
//!   OS's order. A key or value the OS cannot hold (empty key, `=` or NUL in it) reads as unset and
//!   is not set.

use std::io::IsTerminal;
use std::sync::OnceLock;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use super::{OpError, OpRegistry, OpState, OpValue};

pub(super) fn register(registry: &mut OpRegistry) {
    registry.sync("processInfo", info);
    registry.sync("processCwd", cwd);
    registry.sync("processChdir", chdir);
    registry.sync("processHrtime", hrtime);
    registry.sync("processRss", rss);
    registry.sync("ttySize", tty_size);
    registry.sync("envGet", env_get);
    registry.sync("errorPolicy", error_policy);
    registry.sync("envSet", env_set);
    registry.sync("envDelete", env_delete);
    registry.sync("envKeys", env_keys);
}

/// When the process started, as far as Rustron knows: the first time this is called, which
/// `OpState::new` does.
pub(crate) fn start() -> &'static (Instant, SystemTime) {
    static START: OnceLock<(Instant, SystemTime)> = OnceLock::new();
    START.get_or_init(|| (Instant::now(), SystemTime::now()))
}

fn string(s: impl Into<String>) -> OpValue {
    OpValue::String(s.into())
}

/// Node's name for the OS (`process.platform`).
fn platform() -> &'static str {
    match std::env::consts::OS {
        "windows" => "win32",
        "macos" => "darwin",
        other => other,
    }
}

/// Node's name for the CPU architecture (`process.arch`).
fn arch() -> &'static str {
    match std::env::consts::ARCH {
        "x86_64" => "x64",
        "x86" => "ia32",
        "aarch64" => "arm64",
        "powerpc64" => "ppc64",
        other => other,
    }
}

fn info(state: &mut OpState, _: Vec<OpValue>) -> Result<OpValue, OpError> {
    let options = &state.options;
    let exec_path = options.exec_path.to_string_lossy().into_owned();
    let argv0 = std::env::args_os()
        .next()
        .map(|a| a.to_string_lossy().into_owned())
        .unwrap_or_else(|| exec_path.clone());
    let time_origin = start()
        .1
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64() * 1000.0)
        .unwrap_or(0.0);
    let tty = [
        std::io::stdin().is_terminal(),
        std::io::stdout().is_terminal(),
        std::io::stderr().is_terminal(),
    ];
    Ok(OpValue::Object(vec![
        ("pid".into(), OpValue::Number(std::process::id().into())),
        ("ppid".into(), OpValue::Number(parent_pid().into())),
        ("platform".into(), string(platform())),
        ("arch".into(), string(arch())),
        ("execPath".into(), string(exec_path)),
        ("argv0".into(), string(argv0)),
        (
            "args".into(),
            OpValue::Array(options.argv.iter().map(|a| string(a.as_str())).collect()),
        ),
        ("version".into(), string(env!("CARGO_PKG_VERSION"))),
        ("timeOrigin".into(), OpValue::Number(time_origin)),
        (
            "tty".into(),
            OpValue::Array(tty.into_iter().map(OpValue::Bool).collect()),
        ),
    ]))
}

fn cwd(_: &mut OpState, _: Vec<OpValue>) -> Result<OpValue, OpError> {
    let dir = std::env::current_dir().map_err(|e| OpError::from_io(&e, "uv_cwd", None))?;
    Ok(string(dir.to_string_lossy()))
}

fn chdir(_: &mut OpState, args: Vec<OpValue>) -> Result<OpValue, OpError> {
    let Some(OpValue::String(dir)) = args.into_iter().next() else {
        return Err(OpError::with_code(
            "ERR_INVALID_ARG_TYPE",
            "The \"directory\" argument must be of type string",
        ));
    };
    std::env::set_current_dir(&dir).map_err(|e| {
        // Node: `ENOENT: no such file or directory, chdir <cwd> -> '<dir>'`.
        let from = std::env::current_dir().unwrap_or_default();
        let mut err = OpError::from_io(&e, "chdir", Some(&from));
        err.dest = Some(dir);
        err
    })?;
    Ok(OpValue::Undefined)
}

fn hrtime(_: &mut OpState, _: Vec<OpValue>) -> Result<OpValue, OpError> {
    let nanos = start().0.elapsed().as_nanos();
    Ok(OpValue::BigInt(i64::try_from(nanos).unwrap_or(i64::MAX)))
}

fn rss(_: &mut OpState, _: Vec<OpValue>) -> Result<OpValue, OpError> {
    Ok(OpValue::Number(resident_set_size() as f64))
}

fn tty_size(_: &mut OpState, args: Vec<OpValue>) -> Result<OpValue, OpError> {
    let fd = match args.first() {
        Some(OpValue::Number(fd)) if *fd == 1.0 || *fd == 2.0 => *fd as i32,
        _ => {
            return Err(OpError::with_code(
                "ERR_INVALID_ARG_VALUE",
                "The \"fd\" argument must be 1 or 2",
            ))
        }
    };
    Ok(match terminal_size(fd) {
        Some((columns, rows)) => OpValue::Array(vec![
            OpValue::Number(columns.into()),
            OpValue::Number(rows.into()),
        ]),
        None => OpValue::Null,
    })
}

/// A key the OS environment can hold.
fn valid_key(key: &str) -> bool {
    !key.is_empty() && !key.contains(['=', '\0'])
}

fn key_arg(args: &[OpValue]) -> Result<&str, OpError> {
    match args.first() {
        Some(OpValue::String(key)) => Ok(key),
        _ => Err(OpError::with_code(
            "ERR_INVALID_ARG_TYPE",
            "The environment key must be a string",
        )),
    }
}

/// `'node'` or `'electron'`: what an uncaught exception or unhandled rejection does.
fn error_policy(state: &mut OpState, _: Vec<OpValue>) -> Result<OpValue, OpError> {
    Ok(OpValue::String(
        match state.options.errors {
            crate::ErrorPolicy::Node => "node",
            crate::ErrorPolicy::Electron => "electron",
        }
        .into(),
    ))
}

fn env_get(_: &mut OpState, args: Vec<OpValue>) -> Result<OpValue, OpError> {
    let key = key_arg(&args)?;
    if !valid_key(key) {
        return Ok(OpValue::Undefined);
    }
    Ok(match std::env::var_os(key) {
        Some(value) => string(value.to_string_lossy()),
        None => OpValue::Undefined,
    })
}

fn env_set(_: &mut OpState, args: Vec<OpValue>) -> Result<OpValue, OpError> {
    let key = key_arg(&args)?;
    let Some(OpValue::String(value)) = args.get(1) else {
        return Err(OpError::with_code(
            "ERR_INVALID_ARG_TYPE",
            "The environment value must be a string",
        ));
    };
    if valid_key(key) && !value.contains('\0') {
        std::env::set_var(key, value);
    }
    Ok(OpValue::Undefined)
}

fn env_delete(_: &mut OpState, args: Vec<OpValue>) -> Result<OpValue, OpError> {
    let key = key_arg(&args)?;
    if valid_key(key) {
        std::env::remove_var(key);
    }
    Ok(OpValue::Undefined)
}

fn env_keys(_: &mut OpState, _: Vec<OpValue>) -> Result<OpValue, OpError> {
    let keys = std::env::vars_os().map(|(key, _)| key.to_string_lossy().into_owned());
    Ok(OpValue::Array(
        visible_keys(keys)
            .into_iter()
            .map(OpValue::String)
            .collect(),
    ))
}

/// The keys `process.env` lists, in order: without Windows' per-drive working directories (`=C:`
/// entries), which Node hides, and each once (an environment can hold a name twice, and a Proxy's
/// `ownKeys` must not repeat one).
fn visible_keys(keys: impl Iterator<Item = String>) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    keys.filter(|key| !key.starts_with('=') && seen.insert(key.clone()))
        .collect()
}

#[cfg(unix)]
fn parent_pid() -> u32 {
    unsafe { libc::getppid() as u32 }
}

#[cfg(windows)]
fn parent_pid() -> u32 {
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };
    let me = std::process::id();
    // SAFETY: the snapshot handle is checked and closed; the entry is sized as the API requires.
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot == INVALID_HANDLE_VALUE {
            return 0;
        }
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut parent = 0;
        let mut more = Process32FirstW(snapshot, &mut entry) != 0;
        while more {
            if entry.th32ProcessID == me {
                parent = entry.th32ParentProcessID;
                break;
            }
            more = Process32NextW(snapshot, &mut entry) != 0;
        }
        CloseHandle(snapshot);
        parent
    }
}

#[cfg(not(any(unix, windows)))]
fn parent_pid() -> u32 {
    0
}

#[cfg(target_os = "linux")]
fn resident_set_size() -> u64 {
    // The second field of /proc/self/statm is the resident set, in pages.
    let pages = std::fs::read_to_string("/proc/self/statm")
        .ok()
        .and_then(|s| s.split_whitespace().nth(1)?.parse::<u64>().ok())
        .unwrap_or(0);
    let page_size = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
    pages * u64::try_from(page_size).unwrap_or(4096)
}

#[cfg(all(unix, not(target_os = "linux")))]
fn resident_set_size() -> u64 {
    // The peak resident set: the best portable approximation. macOS reports bytes, others KiB.
    let mut usage: libc::rusage = unsafe { std::mem::zeroed() };
    if unsafe { libc::getrusage(libc::RUSAGE_SELF, &mut usage) } != 0 {
        return 0;
    }
    let max = u64::try_from(usage.ru_maxrss).unwrap_or(0);
    if cfg!(target_os = "macos") {
        max
    } else {
        max * 1024
    }
}

#[cfg(windows)]
fn resident_set_size() -> u64 {
    use windows_sys::Win32::System::ProcessStatus::{
        K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS,
    };
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    // SAFETY: the counters struct is sized as the API requires.
    unsafe {
        let mut counters: PROCESS_MEMORY_COUNTERS = std::mem::zeroed();
        let size = std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
        if K32GetProcessMemoryInfo(GetCurrentProcess(), &mut counters, size) == 0 {
            return 0;
        }
        counters.WorkingSetSize as u64
    }
}

#[cfg(not(any(unix, windows)))]
fn resident_set_size() -> u64 {
    0
}

#[cfg(unix)]
fn terminal_size(fd: i32) -> Option<(u16, u16)> {
    let mut size: libc::winsize = unsafe { std::mem::zeroed() };
    // SAFETY: TIOCGWINSZ fills a `winsize`.
    let ok = unsafe { libc::ioctl(fd, libc::TIOCGWINSZ, &mut size) } == 0;
    (ok && size.ws_col > 0).then_some((size.ws_col, size.ws_row))
}

#[cfg(windows)]
fn terminal_size(fd: i32) -> Option<(u16, u16)> {
    use windows_sys::Win32::System::Console::{
        GetConsoleScreenBufferInfo, GetStdHandle, CONSOLE_SCREEN_BUFFER_INFO, STD_ERROR_HANDLE,
        STD_OUTPUT_HANDLE,
    };
    let which = if fd == 1 {
        STD_OUTPUT_HANDLE
    } else {
        STD_ERROR_HANDLE
    };
    // SAFETY: the info struct is filled by the call, which fails on a non-console handle.
    unsafe {
        let mut info: CONSOLE_SCREEN_BUFFER_INFO = std::mem::zeroed();
        if GetConsoleScreenBufferInfo(GetStdHandle(which), &mut info) == 0 {
            return None;
        }
        let window = info.srWindow;
        let columns = u16::try_from(window.Right - window.Left + 1).ok()?;
        let rows = u16::try_from(window.Bottom - window.Top + 1).ok()?;
        Some((columns, rows))
    }
}

#[cfg(not(any(unix, windows)))]
fn terminal_size(_: i32) -> Option<(u16, u16)> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::RuntimeOptions;

    fn state() -> OpState {
        OpState::new(RuntimeOptions {
            argv: vec!["a".into()],
            exec_path: "/bin/x".into(),
            cwd: ".".into(),
            errors: Default::default(),
        })
    }

    #[test]
    fn env_round_trip() {
        let mut state = state();
        let key = || OpValue::String("RUSTRON_OPS_PROCESS_TEST".into());
        env_set(&mut state, vec![key(), OpValue::String("v".into())]).unwrap();
        assert_eq!(
            env_get(&mut state, vec![key()]).unwrap(),
            OpValue::String("v".into())
        );
        let OpValue::Array(keys) = env_keys(&mut state, vec![]).unwrap() else {
            panic!()
        };
        assert!(keys.contains(&key()));
        env_delete(&mut state, vec![key()]).unwrap();
        assert_eq!(
            env_get(&mut state, vec![key()]).unwrap(),
            OpValue::Undefined
        );
    }

    #[test]
    fn invalid_env_keys_are_ignored() {
        let mut state = state();
        for bad in ["", "A=B", "A\0B"] {
            let key = OpValue::String(bad.into());
            env_set(&mut state, vec![key.clone(), OpValue::String("v".into())]).unwrap();
            assert_eq!(env_get(&mut state, vec![key]).unwrap(), OpValue::Undefined);
        }
    }

    #[test]
    fn env_keys_are_listed_once_in_order() {
        let keys = ["B", "=C:", "A", "B", "a"].map(String::from).into_iter();
        assert_eq!(visible_keys(keys), ["B", "A", "a"]);
    }

    #[test]
    fn hrtime_increases() {
        let mut state = state();
        let OpValue::BigInt(a) = hrtime(&mut state, vec![]).unwrap() else {
            panic!()
        };
        let OpValue::BigInt(b) = hrtime(&mut state, vec![]).unwrap() else {
            panic!()
        };
        assert!(b >= a && a >= 0);
    }
}
