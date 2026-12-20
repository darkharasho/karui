//! Facts about the machine for `node:os`, found as libuv finds them:
//!
//! - `osHomedir()`: `$HOME` (`%USERPROFILE%` on Windows) if set, else the user's home from the
//!   password database (the user profile directory on Windows);
//! - `osHostname()`: the host name;
//! - `osUname()`: `[type, release]`, such as `['Linux', '6.8.0-45-generic']` or
//!   `['Windows_NT', '10.0.19045']`;
//! - `osCpus()`: one `[model, speedMHz, user, nice, sys, idle, irq]` per logical CPU, with times in
//!   milliseconds;
//! - `osMemory()`: `[total, free]` bytes of physical memory (`free` is what is available);
//! - `osUserInfo()`: `{ uid, gid, username, homedir, shell }` of the effective user; on Windows
//!   `uid` and `gid` are -1 and `shell` is `null`.
//!
//! On a Unix other than Linux, `osCpus` knows only how many CPUs there are and `osMemory`'s free
//! memory is 0.

use super::{OpError, OpRegistry, OpState, OpValue};

pub(super) fn register(registry: &mut OpRegistry) {
    registry.sync("osHomedir", |_: &mut OpState, _| {
        homedir().map(OpValue::String)
    });
    registry.sync("osHostname", |_: &mut OpState, _| {
        sys::hostname().map(OpValue::String)
    });
    registry.sync("osUname", |_: &mut OpState, _| {
        let (kind, release) = sys::uname()?;
        Ok(OpValue::Array(vec![
            OpValue::String(kind),
            OpValue::String(release),
        ]))
    });
    registry.sync("osCpus", |_: &mut OpState, _| Ok(cpus()));
    registry.sync("osMemory", |_: &mut OpState, _| {
        let (total, free) = sys::memory();
        Ok(OpValue::Array(vec![
            OpValue::Number(total as f64),
            OpValue::Number(free as f64),
        ]))
    });
    registry.sync("osUserInfo", |_: &mut OpState, _| {
        let user = sys::user_info()?;
        let number = |n: Option<u32>| OpValue::Number(n.map_or(-1.0, f64::from));
        Ok(OpValue::Object(vec![
            ("uid".into(), number(user.uid)),
            ("gid".into(), number(user.gid)),
            ("username".into(), OpValue::String(user.username)),
            ("homedir".into(), OpValue::String(user.homedir)),
            (
                "shell".into(),
                user.shell.map_or(OpValue::Null, OpValue::String),
            ),
        ]))
    });
}

struct UserInfo {
    uid: Option<u32>,
    gid: Option<u32>,
    username: String,
    homedir: String,
    shell: Option<String>,
}

/// One logical CPU.
#[derive(Default)]
struct Cpu {
    model: String,
    speed: u64,
    /// user, nice, sys, idle, irq, in milliseconds.
    times: [u64; 5],
}

const HOME_VAR: &str = if cfg!(windows) { "USERPROFILE" } else { "HOME" };

fn homedir() -> Result<String, OpError> {
    match std::env::var_os(HOME_VAR) {
        Some(home) => Ok(home.to_string_lossy().into_owned()),
        None => Ok(sys::user_info()?.homedir),
    }
}

fn cpus() -> OpValue {
    OpValue::Array(
        sys::cpus()
            .into_iter()
            .map(|cpu| {
                let mut fields = vec![
                    OpValue::String(cpu.model),
                    OpValue::Number(cpu.speed as f64),
                ];
                fields.extend(cpu.times.map(|t| OpValue::Number(t as f64)));
                OpValue::Array(fields)
            })
            .collect(),
    )
}

/// How many CPUs, when nothing better is known.
#[cfg_attr(any(target_os = "linux", windows), allow(dead_code))]
fn cpu_count() -> usize {
    std::thread::available_parallelism().map_or(1, |n| n.get())
}

#[cfg(unix)]
mod sys {
    use std::ffi::CStr;
    use std::io;

    use super::{Cpu, OpError, UserInfo};

    fn c_string(chars: &[libc::c_char]) -> String {
        // SAFETY: the kernel and libc NUL-terminate these fields.
        unsafe { CStr::from_ptr(chars.as_ptr()) }
            .to_string_lossy()
            .into_owned()
    }

    pub(super) fn hostname() -> Result<String, OpError> {
        let mut buf = [0 as libc::c_char; 256];
        // SAFETY: the buffer is as long as we say; the last byte stays NUL.
        if unsafe { libc::gethostname(buf.as_mut_ptr(), buf.len() - 1) } != 0 {
            return Err(OpError::from_io(
                &io::Error::last_os_error(),
                "uv_os_gethostname",
                None,
            ));
        }
        Ok(c_string(&buf))
    }

    pub(super) fn uname() -> Result<(String, String), OpError> {
        // SAFETY: utsname is plain data that uname fills.
        let mut name: libc::utsname = unsafe { std::mem::zeroed() };
        if unsafe { libc::uname(&mut name) } != 0 {
            return Err(OpError::from_io(
                &io::Error::last_os_error(),
                "uv_os_uname",
                None,
            ));
        }
        Ok((c_string(&name.sysname), c_string(&name.release)))
    }

    pub(super) fn user_info() -> Result<UserInfo, OpError> {
        let mut buf = vec![0 as libc::c_char; 4096];
        loop {
            // SAFETY: passwd is plain data; getpwuid_r fills it with pointers into `buf`, which
            // outlives every read below.
            let mut pw: libc::passwd = unsafe { std::mem::zeroed() };
            let mut result: *mut libc::passwd = std::ptr::null_mut();
            let rc = unsafe {
                libc::getpwuid_r(
                    libc::geteuid(),
                    &mut pw,
                    buf.as_mut_ptr(),
                    buf.len(),
                    &mut result,
                )
            };
            if rc == libc::ERANGE && buf.len() < 1 << 20 {
                buf.resize(buf.len() * 2, 0);
                continue;
            }
            if result.is_null() {
                let err = if rc == 0 {
                    io::Error::from(io::ErrorKind::NotFound)
                } else {
                    io::Error::from_raw_os_error(rc)
                };
                return Err(OpError::from_io(&err, "uv_os_get_passwd", None));
            }
            let text = |p: *const libc::c_char| {
                if p.is_null() {
                    String::new()
                } else {
                    // SAFETY: getpwuid_r's strings are NUL-terminated and live in `buf`.
                    unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned()
                }
            };
            return Ok(UserInfo {
                uid: Some(pw.pw_uid),
                gid: Some(pw.pw_gid),
                username: text(pw.pw_name),
                homedir: text(pw.pw_dir),
                shell: Some(text(pw.pw_shell)),
            });
        }
    }

    #[cfg(target_os = "linux")]
    pub(super) fn cpus() -> Vec<Cpu> {
        // SAFETY: sysconf has no preconditions.
        let ticks = unsafe { libc::sysconf(libc::_SC_CLK_TCK) };
        let ms_per_tick = if ticks > 0 { 1000 / ticks as u64 } else { 10 };
        let stat = std::fs::read_to_string("/proc/stat").unwrap_or_default();
        let info = std::fs::read_to_string("/proc/cpuinfo").unwrap_or_default();
        let models: Vec<&str> = info
            .lines()
            .filter_map(|line| {
                let (key, value) = line.split_once(':')?;
                (key.trim() == "model name").then(|| value.trim())
            })
            .collect();
        let mut cpus: Vec<Cpu> = stat
            .lines()
            .filter_map(|line| {
                let mut fields = line.split_whitespace();
                let id: usize = fields.next()?.strip_prefix("cpu")?.parse().ok()?;
                // user nice system idle iowait irq
                let n: Vec<u64> = fields.take(6).map(|f| f.parse().unwrap_or(0)).collect();
                let field = |i: usize| n.get(i).copied().unwrap_or(0) * ms_per_tick;
                let speed = std::fs::read_to_string(format!(
                    "/sys/devices/system/cpu/cpu{id}/cpufreq/scaling_cur_freq"
                ))
                .ok()
                .and_then(|s| s.trim().parse::<u64>().ok())
                .map_or(0, |khz| khz / 1000);
                let model = models
                    .get(id)
                    .or(models.first())
                    .copied()
                    .unwrap_or("unknown");
                Some(Cpu {
                    model: model.to_owned(),
                    speed,
                    times: [field(0), field(1), field(2), field(3), field(5)],
                })
            })
            .collect();
        if cpus.is_empty() {
            cpus.resize_with(super::cpu_count(), Cpu::default);
        }
        cpus
    }

    #[cfg(not(target_os = "linux"))]
    pub(super) fn cpus() -> Vec<Cpu> {
        (0..super::cpu_count())
            .map(|_| Cpu {
                model: "unknown".into(),
                ..Cpu::default()
            })
            .collect()
    }

    #[cfg(target_os = "linux")]
    pub(super) fn memory() -> (u64, u64) {
        let info = std::fs::read_to_string("/proc/meminfo").unwrap_or_default();
        let field = |name: &str| {
            info.lines().find_map(|line| {
                let kib = line.strip_prefix(name)?.trim().strip_suffix("kB")?;
                kib.trim().parse::<u64>().ok().map(|k| k * 1024)
            })
        };
        (
            field("MemTotal:").unwrap_or(0),
            field("MemAvailable:").or(field("MemFree:")).unwrap_or(0),
        )
    }

    #[cfg(not(target_os = "linux"))]
    pub(super) fn memory() -> (u64, u64) {
        // SAFETY: sysconf has no preconditions.
        let (pages, size) = unsafe {
            (
                libc::sysconf(libc::_SC_PHYS_PAGES),
                libc::sysconf(libc::_SC_PAGESIZE),
            )
        };
        ((pages.max(0) as u64) * (size.max(0) as u64), 0)
    }
}

#[cfg(windows)]
mod sys {
    use std::ffi::OsString;
    use std::io;
    use std::os::windows::ffi::OsStringExt;

    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};

    use super::{Cpu, OpError, UserInfo};

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(Some(0)).collect()
    }

    fn string(buf: &[u16]) -> String {
        let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        OsString::from_wide(&buf[..end])
            .to_string_lossy()
            .into_owned()
    }

    fn last_error(syscall: &str) -> OpError {
        OpError::from_io(&io::Error::last_os_error(), syscall, None)
    }

    pub(super) fn hostname() -> Result<String, OpError> {
        use windows_sys::Win32::System::SystemInformation::{
            ComputerNamePhysicalDnsHostname, GetComputerNameExW,
        };
        let mut buf = [0u16; 256];
        let mut len = buf.len() as u32;
        // SAFETY: `len` is the buffer's length in UTF-16 units.
        let ok = unsafe {
            GetComputerNameExW(ComputerNamePhysicalDnsHostname, buf.as_mut_ptr(), &mut len)
        };
        if ok == 0 {
            return Err(last_error("uv_os_gethostname"));
        }
        Ok(string(&buf[..len as usize]))
    }

    pub(super) fn uname() -> Result<(String, String), OpError> {
        use windows_sys::Wdk::System::SystemServices::RtlGetVersion;
        use windows_sys::Win32::System::SystemInformation::OSVERSIONINFOW;
        let mut info = OSVERSIONINFOW {
            dwOSVersionInfoSize: std::mem::size_of::<OSVERSIONINFOW>() as u32,
            ..Default::default()
        };
        // SAFETY: the struct's size field is set, as RtlGetVersion requires.
        if unsafe { RtlGetVersion(&mut info) } != 0 {
            return Err(OpError::with_code("ENOSYS", "RtlGetVersion failed"));
        }
        let release = format!(
            "{}.{}.{}",
            info.dwMajorVersion, info.dwMinorVersion, info.dwBuildNumber
        );
        Ok(("Windows_NT".into(), release))
    }

    pub(super) fn user_info() -> Result<UserInfo, OpError> {
        use windows_sys::Win32::Security::TOKEN_READ;
        use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
        use windows_sys::Win32::System::WindowsProgramming::GetUserNameW;
        use windows_sys::Win32::UI::Shell::GetUserProfileDirectoryW;

        let mut name = [0u16; 257];
        let mut len = name.len() as u32;
        // SAFETY: `len` is the buffer's length in UTF-16 units.
        if unsafe { GetUserNameW(name.as_mut_ptr(), &mut len) } == 0 {
            return Err(last_error("uv_os_get_passwd"));
        }

        let mut token: HANDLE = std::ptr::null_mut();
        // SAFETY: the pseudo-handle of this process needs no closing; the token does.
        if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_READ, &mut token) } == 0 {
            return Err(last_error("uv_os_get_passwd"));
        }
        let mut home = vec![0u16; 260];
        let mut size = home.len() as u32;
        // SAFETY: `size` is the buffer's length; on a short buffer it becomes the length needed.
        let mut ok = unsafe { GetUserProfileDirectoryW(token, home.as_mut_ptr(), &mut size) };
        if ok == 0 && size as usize > home.len() {
            home.resize(size as usize, 0);
            ok = unsafe { GetUserProfileDirectoryW(token, home.as_mut_ptr(), &mut size) };
        }
        let error = (ok == 0).then(|| last_error("uv_os_get_passwd"));
        // SAFETY: the token is open and not used after this.
        unsafe { CloseHandle(token) };
        if let Some(error) = error {
            return Err(error);
        }
        Ok(UserInfo {
            uid: None,
            gid: None,
            username: string(&name),
            homedir: string(&home),
            shell: None,
        })
    }

    pub(super) fn cpus() -> Vec<Cpu> {
        use windows_sys::Wdk::System::SystemInformation::{
            NtQuerySystemInformation, SystemProcessorPerformanceInformation,
        };
        use windows_sys::Win32::System::Registry::{
            RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD, RRF_RT_REG_SZ,
        };
        use windows_sys::Win32::System::WindowsProgramming::SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION;

        use windows_sys::Win32::System::SystemInformation::{GetSystemInfo, SYSTEM_INFO};

        let mut info = SYSTEM_INFO::default();
        // SAFETY: GetSystemInfo fills the struct.
        unsafe { GetSystemInfo(&mut info) };
        let count = (info.dwNumberOfProcessors as usize).max(1);
        let mut perf = vec![SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION::default(); count];
        let size = std::mem::size_of_val(perf.as_slice()) as u32;
        let mut returned = 0u32;
        // SAFETY: the buffer is `size` bytes of the structs this class fills.
        let status = unsafe {
            NtQuerySystemInformation(
                SystemProcessorPerformanceInformation,
                perf.as_mut_ptr().cast(),
                size,
                &mut returned,
            )
        };
        let filled = if status == 0 {
            returned as usize / std::mem::size_of::<SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION>()
        } else {
            0
        };

        (0..count)
            .map(|i| {
                let key = wide(&format!(
                    "HARDWARE\\DESCRIPTION\\System\\CentralProcessor\\{i}"
                ));
                let mut mhz = 0u32;
                let mut mhz_size = std::mem::size_of::<u32>() as u32;
                // SAFETY: the value is a DWORD read into a u32 of the stated size.
                let speed = unsafe {
                    RegGetValueW(
                        HKEY_LOCAL_MACHINE,
                        key.as_ptr(),
                        wide("~MHz").as_ptr(),
                        RRF_RT_REG_DWORD,
                        std::ptr::null_mut(),
                        (&mut mhz as *mut u32).cast(),
                        &mut mhz_size,
                    )
                } == 0;
                let mut model = [0u16; 256];
                let mut model_size = std::mem::size_of_val(&model) as u32;
                // SAFETY: the value is a string read into a buffer of the stated byte size.
                let has_model = unsafe {
                    RegGetValueW(
                        HKEY_LOCAL_MACHINE,
                        key.as_ptr(),
                        wide("ProcessorNameString").as_ptr(),
                        RRF_RT_REG_SZ,
                        std::ptr::null_mut(),
                        model.as_mut_ptr().cast(),
                        &mut model_size,
                    )
                } == 0;
                let mut times = [0u64; 5];
                if i < filled {
                    // 100-ns units; kernel time includes idle time. Reserved1[1] is the
                    // interrupt time.
                    let p = &perf[i];
                    let ms = |t: i64| (t.max(0) as u64) / 10_000;
                    times = [
                        ms(p.UserTime),
                        0,
                        ms(p.KernelTime - p.IdleTime),
                        ms(p.IdleTime),
                        ms(p.Reserved1[1]),
                    ];
                }
                Cpu {
                    model: if has_model {
                        string(&model)
                    } else {
                        "unknown".into()
                    },
                    speed: if speed { mhz.into() } else { 0 },
                    times,
                }
            })
            .collect()
    }

    pub(super) fn memory() -> (u64, u64) {
        use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
        let mut status = MEMORYSTATUSEX {
            dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
            ..Default::default()
        };
        // SAFETY: the struct's length field is set, as the call requires.
        if unsafe { GlobalMemoryStatusEx(&mut status) } == 0 {
            return (0, 0);
        }
        (status.ullTotalPhys, status.ullAvailPhys)
    }
}

#[cfg(not(any(unix, windows)))]
mod sys {
    use super::{Cpu, OpError, UserInfo};

    fn unsupported() -> OpError {
        OpError::with_code("ENOSYS", "not supported on this platform")
    }

    pub(super) fn hostname() -> Result<String, OpError> {
        Err(unsupported())
    }

    pub(super) fn uname() -> Result<(String, String), OpError> {
        Err(unsupported())
    }

    pub(super) fn user_info() -> Result<UserInfo, OpError> {
        Err(unsupported())
    }

    pub(super) fn cpus() -> Vec<Cpu> {
        Vec::new()
    }

    pub(super) fn memory() -> (u64, u64) {
        (0, 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn facts_are_plausible() {
        assert!(!sys::hostname().unwrap().is_empty());
        let (kind, release) = sys::uname().unwrap();
        let expected = if cfg!(windows) {
            "Windows_NT"
        } else if cfg!(target_os = "linux") {
            "Linux"
        } else {
            &kind
        };
        assert_eq!(kind, expected);
        assert!(!release.is_empty());
        assert!(!sys::cpus().is_empty());
        let (total, free) = sys::memory();
        assert!(total > 0 && free <= total);
        assert!(!sys::user_info().unwrap().username.is_empty());
    }
}
