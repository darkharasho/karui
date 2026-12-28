//! An installed app in a temp folder: this crate's binary as `hml`, a shell script as `hml-host`.
//! Its PATH holds only stand-ins, so no real dialog or browser can open.
#![allow(dead_code, reason = "each test file uses its own part")]

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

/// No wait is meant to last this long.
pub const TIMEOUT: Duration = Duration::from_secs(60);

pub struct Rig {
    pub root: PathBuf,
}

impl Rig {
    pub fn new(test: &str) -> Rig {
        // The characters a shell, a desktop entry or a URL would trip over.
        let root = std::env::temp_dir().join(format!("karui-rescue-{test} 'a \"b\" é %20-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for dir in ["config", "cache", "run", "bin", "apps", "mount/resources/app"] {
            std::fs::create_dir_all(root.join(dir)).unwrap();
        }
        let rig = Rig { root };
        rig.set_version("1.0.0");
        rig.write("mount/resources/karui-app.json", r#"{"name":"HML"}"#);
        // By another process: one started by another test meanwhile would inherit the open file, and
        // running it would fail with "text file busy".
        let copied = Command::new("cp").arg(env!("CARGO_BIN_EXE_karui-rescue")).arg(rig.launcher()).status().unwrap();
        assert!(copied.success());
        rig.script("mount/hml-host", "[ \"$1\" = --probe ] && echo ok && exit\necho started >> \"$ROOT/host\"\n");
        rig
    }

    pub fn launcher(&self) -> PathBuf {
        self.root.join("mount/hml")
    }

    pub fn write(&self, path: &str, text: &str) {
        std::fs::write(self.root.join(path), text).unwrap();
    }

    pub fn read(&self, path: &str) -> String {
        std::fs::read_to_string(self.root.join(path)).unwrap_or_default()
    }

    pub fn exists(&self, path: &str) -> bool {
        self.root.join(path).exists()
    }

    pub fn set_version(&self, version: &str) {
        self.write("mount/resources/app/package.json", &format!(r#"{{"name":"hml","version":"{version}"}}"#));
    }

    /// A shell script, in which `$ROOT` is this rig's folder. Written by another process: see `new`.
    pub fn script(&self, path: &str, body: &str) {
        let write = "printf '%s' \"$2\" > \"$1.new\" && chmod 755 \"$1.new\" && mv \"$1.new\" \"$1\"";
        let mut shell = Command::new("/bin/sh");
        shell.args(["-c", write, "sh"]).arg(self.root.join(path)).arg(format!("#!/bin/sh\n{body}"));
        assert!(shell.status().unwrap().success());
    }

    /// A stand-in for a program on PATH: it writes its arguments, one to a line, to `<name>.told`.
    pub fn stand_in(&self, name: &str, then: &str) {
        let tell = format!("printf '%s\\n' \"$@\" > \"$ROOT/{name}.told.$$\"\n/bin/mv \"$ROOT/{name}.told.$$\" \"$ROOT/{name}.told\"\n");
        self.script(&format!("bin/{name}"), &(tell + then));
    }

    pub fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(self.launcher());
        command
            .args(args)
            .current_dir(&self.root)
            .env_clear()
            .env("ROOT", &self.root)
            .env("PATH", self.root.join("bin"))
            .env("HOME", &self.root)
            .env("XDG_CONFIG_HOME", self.root.join("config"))
            .env("XDG_CACHE_HOME", self.root.join("cache"))
            .env("XDG_RUNTIME_DIR", self.root.join("run"))
            // Never the owner's session bus or display: only stand-ins could open anything here.
            .env("DBUS_SESSION_BUS_ADDRESS", "unix:path=/nonexistent")
            .env("DISPLAY", ":nonexistent")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        command
    }

    pub fn wait_for(&self, path: &str) {
        let deadline = Instant::now() + TIMEOUT;
        while !self.exists(path) {
            assert!(Instant::now() < deadline, "waited in vain for {path}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// A program that is killed if the test ends before [`Running::finish`].
pub struct Running(Option<Child>);

impl Running {
    pub fn start(command: &mut Command) -> Running {
        Running(Some(command.spawn().unwrap()))
    }

    pub fn id(&self) -> u32 {
        self.0.as_ref().unwrap().id()
    }

    pub fn finish(mut self) -> Output {
        let child = self.0.as_mut().unwrap();
        let deadline = Instant::now() + TIMEOUT;
        // The output is a few lines, far less than a pipe holds.
        while child.try_wait().unwrap().is_none() {
            assert!(Instant::now() < deadline, "still running after {TIMEOUT:?}");
            std::thread::sleep(Duration::from_millis(10));
        }
        self.0.take().unwrap().wait_with_output().unwrap()
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        if let Some(mut child) = self.0.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

pub fn run(command: &mut Command) -> Output {
    Running::start(command).finish()
}

pub fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

/// Where every write fails.
pub fn full() -> std::fs::File {
    std::fs::OpenOptions::new().write(true).open("/dev/full").unwrap()
}

/// No file the command writes can get larger than `bytes`: writing more fails.
pub fn limit_files(command: &mut Command, bytes: u64) -> &mut Command {
    use std::os::unix::process::CommandExt;
    let limit = move || {
        let limit = libc::rlimit { rlim_cur: bytes, rlim_max: bytes };
        // SAFETY: plain calls that may be made after a fork. Without the signal the write fails.
        let is_set = unsafe {
            libc::signal(libc::SIGXFSZ, libc::SIG_IGN);
            libc::setrlimit(libc::RLIMIT_FSIZE, &limit) == 0
        };
        if is_set { Ok(()) } else { Err(std::io::Error::last_os_error()) }
    };
    // SAFETY: `limit` only makes those calls.
    unsafe { command.pre_exec(limit) }
}

pub fn is_executable(path: &Path) -> bool {
    std::fs::metadata(path).unwrap().permissions().mode() & 0o777 == 0o755
}
