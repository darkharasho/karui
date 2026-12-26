//! Spawns an engine and measures / kills its whole process tree.
use std::io;
use std::process::{Child, Command};
#[cfg(not(windows))]
use sysinfo::{Pid, ProcessesToUpdate, System};

pub struct MemReading {
    pub mb: f64,
    pub kind: &'static str,
}

pub struct Spawned {
    child: Child,
    #[cfg(windows)]
    job: win32job::Job,
}

#[cfg(windows)]
pub const MEM_KIND: &str = "private bytes";
#[cfg(not(windows))]
pub const MEM_KIND: &str = "PSS";

pub fn spawn(mut cmd: Command) -> io::Result<Spawned> {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // Own process group so the whole tree can be signalled.
        cmd.process_group(0);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // Start suspended so the process is in the job before it can create children.
        cmd.creation_flags(win::CREATE_SUSPENDED);
    }
    let mut child = cmd.spawn()?;
    #[cfg(windows)]
    {
        return match win::attach_and_resume(&child) {
            Ok(job) => Ok(Spawned { child, job }),
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                Err(e)
            }
        };
    }
    #[cfg(not(windows))]
    {
        let _ = &mut child;
        Ok(Spawned { child })
    }
}

#[cfg(windows)]
mod win {
    use std::ffi::c_void;
    use std::io;
    use std::os::windows::io::AsRawHandle;
    use std::process::Child;
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::System::JobObjects::{
        JobObjectBasicProcessIdList, QueryInformationJobObject, TerminateJobObject,
        JOBOBJECT_BASIC_PROCESS_ID_LIST,
    };
    use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX};
    use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};

    pub const CREATE_SUSPENDED: u32 = 0x0000_0004;

    #[link(name = "ntdll")]
    extern "system" {
        fn NtResumeProcess(process: *mut c_void) -> i32;
    }

    fn err(e: impl std::fmt::Display) -> io::Error {
        io::Error::other(e.to_string())
    }

    pub fn handle(h: isize) -> HANDLE {
        HANDLE(h as *mut c_void)
    }

    /// Puts the (suspended) child into a kill-on-close job, then resumes it.
    /// NtResumeProcess resumes every thread of the process, which for a fresh
    /// CREATE_SUSPENDED process is just the initial thread; it avoids a toolhelp
    /// thread enumeration.
    pub fn attach_and_resume(child: &Child) -> io::Result<win32job::Job> {
        let job = win32job::Job::create().map_err(err)?;
        let mut info = job.query_extended_limit_info().map_err(err)?;
        info.limit_kill_on_job_close();
        job.set_extended_limit_info(&info).map_err(err)?;
        job.assign_process(child.as_raw_handle() as isize).map_err(err)?;
        let status = unsafe { NtResumeProcess(child.as_raw_handle()) };
        if status < 0 {
            return Err(err(format!("NtResumeProcess failed: {status:#x}")));
        }
        Ok(job)
    }

    /// Pids of every process currently in the job, whatever their parent.
    pub fn job_pids(job: &win32job::Job) -> Vec<u32> {
        const MAX: usize = 4096;
        // Header (2 x u32) followed by the pid array, as usize slots.
        let mut buf = vec![0usize; 2 + MAX];
        let ok = unsafe {
            QueryInformationJobObject(
                Some(handle(job.handle())),
                JobObjectBasicProcessIdList,
                buf.as_mut_ptr() as *mut c_void,
                (buf.len() * std::mem::size_of::<usize>()) as u32,
                None,
            )
        };
        if ok.is_err() {
            return Vec::new();
        }
        let list = unsafe { &*(buf.as_ptr() as *const JOBOBJECT_BASIC_PROCESS_ID_LIST) };
        let n = (list.NumberOfProcessIdsInList as usize).min(MAX);
        let ids = unsafe { std::slice::from_raw_parts(list.ProcessIdList.as_ptr(), n) };
        ids.to_vec().into_iter().map(|p| p as u32).collect()
    }

    /// PrivateUsage (private bytes) of one process.
    pub fn private_bytes(pid: u32) -> u64 {
        unsafe {
            let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
                return 0;
            };
            let mut c = PROCESS_MEMORY_COUNTERS_EX::default();
            let ok = GetProcessMemoryInfo(
                h,
                &mut c as *mut PROCESS_MEMORY_COUNTERS_EX as *mut PROCESS_MEMORY_COUNTERS,
                std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
            );
            let _ = CloseHandle(h);
            if ok.is_ok() { c.PrivateUsage as u64 } else { 0 }
        }
    }

    pub fn terminate(job: &win32job::Job) {
        unsafe {
            let _ = TerminateJobObject(handle(job.handle()), 1);
        }
    }
}

#[cfg(target_os = "linux")]
fn is_thread(p: &sysinfo::Process) -> bool {
    // sysinfo lists threads as processes on Linux; they share the parent's memory.
    p.thread_kind().is_some()
}
#[cfg(all(not(windows), not(target_os = "linux")))]
fn is_thread(_: &sysinfo::Process) -> bool {
    false
}

#[cfg(not(windows))]
fn descendants(sys: &System, root: u32) -> Vec<u32> {
    let mut all = vec![root];
    let mut i = 0;
    while i < all.len() {
        let parent = Pid::from_u32(all[i]);
        for (pid, p) in sys.processes() {
            if p.parent() == Some(parent) && !is_thread(p) && !all.contains(&pid.as_u32()) {
                all.push(pid.as_u32());
            }
        }
        i += 1;
    }
    all
}

impl Spawned {
    /// Takes the child's piped stdout, if the command was spawned with `Stdio::piped()`.
    pub fn take_stdout(&mut self) -> Option<std::process::ChildStdout> {
        self.child.stdout.take()
    }

    pub fn pid(&self) -> u32 {
        self.child.id()
    }

    /// The launched process's own exit, if it has already ended (without waiting).
    pub fn try_exit(&mut self) -> Option<std::process::ExitStatus> {
        self.child.try_wait().ok().flatten()
    }

    /// utime + stime, in clock ticks, of every process in the tree (threads included, as
    /// `/proc/<pid>/stat` sums them).
    #[cfg(target_os = "linux")]
    pub fn tree_cpu_ticks(&self) -> CpuTicks {
        self.tree_processes()
            .into_iter()
            .filter_map(|(pid, _)| Some((pid, stat_ticks(&std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?)?)))
            .collect()
    }

    /// Every process the memory reading covers, with its name.
    #[cfg(not(windows))]
    pub fn tree_processes(&self) -> Vec<(u32, String)> {
        let mut sys = System::new();
        sys.refresh_processes(ProcessesToUpdate::All, true);
        descendants(&sys, self.pid())
            .into_iter()
            .map(|p| (p, sys.process(Pid::from_u32(p)).map_or(String::new(), |pr| pr.name().to_string_lossy().into_owned())))
            .collect()
    }

    #[cfg(windows)]
    pub fn tree_memory_mb(&self) -> MemReading {
        // Every process actually in the job, regardless of parentage.
        let bytes: u64 = win::job_pids(&self.job).into_iter().map(win::private_bytes).sum();
        MemReading { mb: bytes as f64 / (1024.0 * 1024.0), kind: MEM_KIND }
    }

    #[cfg(not(windows))]
    pub fn tree_memory_mb(&self) -> MemReading {
        let mut sys = System::new();
        sys.refresh_processes(ProcessesToUpdate::All, true);
        let bytes: u64 = descendants(&sys, self.pid()).iter().map(|p| pss_bytes(*p)).sum();
        MemReading { mb: bytes as f64 / (1024.0 * 1024.0), kind: MEM_KIND }
    }

    #[cfg(windows)]
    pub fn kill_tree(&mut self) {
        // Terminates every member of the job synchronously-enough; kill-on-close is the backstop.
        win::terminate(&self.job);
        let _ = self.child.kill();
        let _ = self.child.wait();
    }

    #[cfg(not(windows))]
    pub fn kill_tree(&mut self) {
        let mut sys = System::new();
        sys.refresh_processes(ProcessesToUpdate::All, true);
        let pids = descendants(&sys, self.pid());
        for p in &pids {
            if let Some(pr) = sys.process(Pid::from_u32(*p)) {
                pr.kill();
            }
        }
        // Catch stragglers that reparented away from the tree.
        // The group id equals the child's pid (`process_group(0)`).
        let _ = signal_group(self.pid() as libc::pid_t, libc::SIGKILL);
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for Spawned {
    /// A `Spawned` dropped on an early return (`?`) must not leak the app: kill the tree unless
    /// the child was already reaped (`kill_tree` waits, so it is not killed twice).
    fn drop(&mut self) {
        if !matches!(self.child.try_wait(), Ok(Some(_))) {
            self.kill_tree();
        }
    }
}

/// Sends `sig` to every process in group `pgid`, with the syscall. Never shell out to `kill` for
/// this: procps-ng 4.0.4 (Ubuntu 24.04) misreads `kill -KILL -1730933` as pid -1, which is every
/// process of the user.
///
/// Refuses (`InvalidInput`, logged once) an id that cannot be a group the bench started: `pgid <= 1`
/// (0 is the caller's own group; `killpg(1)` is `kill(-1)`, everything) and the caller's own group.
#[cfg(unix)]
pub(crate) fn signal_group(pgid: libc::pid_t, sig: libc::c_int) -> io::Result<()> {
    // SAFETY: getpgrp has no preconditions and cannot fail.
    if pgid <= 1 || pgid == unsafe { libc::getpgrp() } {
        static LOGGED: std::sync::Once = std::sync::Once::new();
        LOGGED.call_once(|| eprintln!("karui-bench: refusing to send signal {sig} to process group {pgid}"));
        return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("refusing to signal process group {pgid}")));
    }
    // SAFETY: killpg has no memory effects.
    if unsafe { libc::killpg(pgid, sig) } == -1 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// CPU time used so far, per pid, in clock ticks.
#[cfg(target_os = "linux")]
pub type CpuTicks = std::collections::HashMap<u32, u64>;

#[cfg(target_os = "linux")]
fn stat_ticks(stat: &str) -> Option<u64> {
    // Fields after the parenthesised name start at field 3; utime and stime are 14 and 15.
    let mut fields = stat.rsplit_once(')')?.1.split_whitespace().skip(11);
    let utime: u64 = fields.next()?.parse().ok()?;
    let stime: u64 = fields.next()?.parse().ok()?;
    Some(utime + stime)
}

/// CPU used between two readings of a tree, as percent of one core. A process that started in
/// between counts from zero; one that ended in between is not counted.
#[cfg(target_os = "linux")]
pub fn cpu_percent(before: &CpuTicks, after: &CpuTicks, ticks_per_s: f64, seconds: f64) -> f64 {
    let ticks: u64 = after.iter().map(|(pid, t)| t.saturating_sub(before.get(pid).copied().unwrap_or(0))).sum();
    ticks as f64 / ticks_per_s / seconds * 100.0
}

#[cfg(not(windows))]
fn pss_bytes(pid: u32) -> u64 {
    let Ok(s) = std::fs::read_to_string(format!("/proc/{pid}/smaps_rollup")) else {
        return 0;
    };
    s.lines()
        .find_map(|l| l.strip_prefix("Pss:"))
        .and_then(|v| v.trim().trim_end_matches("kB").trim().parse::<u64>().ok())
        .map_or(0, |kb| kb * 1024)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[cfg(target_os = "linux")]
    #[test]
    fn stat_ticks_are_utime_plus_stime_whatever_the_name() {
        // Field 2 (comm) may hold spaces and parentheses; utime and stime are fields 14 and 15.
        let stat = "42 (a) b (c)) S 1 42 42 0 -1 4194560 900 800 1 2 250 50 7 9 20 0 3 0 100 1000 200";
        assert_eq!(stat_ticks(stat), Some(300));
        assert_eq!(stat_ticks("garbage"), None);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn cpu_percent_counts_new_processes_and_ignores_gone_ones() {
        let before = [(1, 100), (2, 50)].into();
        let after = [(1, 300), (3, 40)].into();
        // 240 ticks at 100 Hz over 20 s is 12% of one core.
        assert_eq!(cpu_percent(&before, &after, 100.0, 20.0), 12.0);
    }

    #[test]
    fn signal_group_refuses_ids_that_are_not_a_started_group() {
        let own = unsafe { libc::getpgrp() };
        for pgid in [0, 1, -1, -2, libc::pid_t::MIN, own] {
            // Signal 0 only probes, so this test is harmless even if the refusal breaks.
            let err = signal_group(pgid, 0).expect_err(&format!("group {pgid} was not refused"));
            assert_eq!(err.kind(), io::ErrorKind::InvalidInput, "{pgid}");
            assert!(err.to_string().contains("refusing"), "{pgid}: {err}");
        }
    }
}
