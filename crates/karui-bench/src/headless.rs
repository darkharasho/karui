//! A headless `cage` session, so bench windows never appear on the owner's desktop. Every run of
//! both engines launches inside the one session; the bench measures only the app's own process
//! tree, never cage or Xwayland.
use anyhow::{anyhow, bail, Context, Result};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

pub struct Headless {
    cage: Child,
    runtime_dir: tempfile::TempDir,
    wayland_display: String,
    x_display: String,
}

impl Headless {
    /// Starts cage on a headless output with no input devices, in its own 0700 runtime dir, and
    /// reads back the `WAYLAND_DISPLAY` and `DISPLAY` it gives its client.
    pub fn start() -> Result<Headless> {
        use std::os::unix::fs::PermissionsExt;
        use std::os::unix::process::CommandExt;
        let runtime_dir = tempfile::tempdir()?;
        std::fs::set_permissions(runtime_dir.path(), std::fs::Permissions::from_mode(0o700))?;
        let info = runtime_dir.path().join("displays.txt");
        let script = format!("echo \"$WAYLAND_DISPLAY $DISPLAY\" > '{}'; exec sleep 100000", info.display());
        let cage = Command::new("cage")
            .args(["--", "sh", "-c", &script])
            .env("XDG_RUNTIME_DIR", runtime_dir.path())
            .env("WLR_BACKENDS", "headless")
            .env("WLR_LIBINPUT_NO_DEVICES", "1")
            .env("WLR_HEADLESS_OUTPUTS", "1")
            .env_remove("WAYLAND_DISPLAY")
            .env_remove("DISPLAY")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .process_group(0)
            .spawn()
            .context("starting cage (install it, or pass --visible)")?;
        let mut session = Headless { cage, runtime_dir, wayland_display: String::new(), x_display: String::new() };
        let deadline = Instant::now() + Duration::from_secs(20);
        let text = loop {
            match std::fs::read_to_string(&info) {
                Ok(t) if t.ends_with('\n') => break t,
                _ if Instant::now() > deadline => bail!("cage did not report its displays within 20 s"),
                _ => {}
            }
            if let Some(status) = session.cage.try_wait()? {
                bail!("cage exited early ({status})");
            }
            std::thread::sleep(Duration::from_millis(50));
        };
        let mut parts = text.split_whitespace();
        session.wayland_display = parts.next().ok_or_else(|| anyhow!("cage gave no WAYLAND_DISPLAY"))?.to_string();
        session.x_display = parts.next().ok_or_else(|| anyhow!("cage gave no DISPLAY (Xwayland missing?)"))?.to_string();
        Ok(session)
    }

    /// The environment that puts a launched app inside the session.
    pub fn env(&self) -> Vec<(&'static str, String)> {
        vec![
            ("XDG_RUNTIME_DIR", self.runtime_dir.path().display().to_string()),
            ("WAYLAND_DISPLAY", self.wayland_display.clone()),
            ("DISPLAY", self.x_display.clone()),
        ]
    }

    pub fn cage_pid(&self) -> u32 {
        self.cage.id()
    }

    pub fn runtime_dir(&self) -> &std::path::Path {
        self.runtime_dir.path()
    }

    /// Fails if any measured pid is cage or one of its own processes (Xwayland, the placeholder
    /// client). `names` pairs each measured pid with its process name.
    pub fn check_excluded(&self, measured: &[(u32, String)]) -> Result<()> {
        let cage = self.cage_pid();
        for (pid, name) in measured {
            if *pid == cage || name == "cage" || name.starts_with("Xwayland") {
                bail!("the measured tree includes the compositor side: {name} (pid {pid})");
            }
        }
        Ok(())
    }

    /// Stops cage and everything it started (Xwayland included).
    pub fn shutdown(&mut self) {
        let pgid = self.cage.id();
        let _ = Command::new("kill").args(["-TERM", &format!("-{pgid}")]).stderr(Stdio::null()).status();
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            if matches!(self.cage.try_wait(), Ok(Some(_))) {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = Command::new("kill").args(["-KILL", &format!("-{pgid}")]).stderr(Stdio::null()).status();
        let _ = self.cage.wait();
    }
}

impl Drop for Headless {
    fn drop(&mut self) {
        self.shutdown();
    }
}

