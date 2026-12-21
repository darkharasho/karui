//! A headless `cage` session, so bench windows never appear on the owner's desktop. Every run of
//! both engines launches inside the one session; the bench measures only the app's own process
//! tree, never cage, Xwayland or the bus daemon.
//!
//! The session also owns a private D-Bus session bus (a `dbus-daemon` listening on a socket in the
//! session's 0700 runtime dir). Cage and every launched app get its address, and the owner's
//! `DBUS_SESSION_BUS_ADDRESS` is removed, so notifications, trays and portals never reach the
//! owner's desktop. (`--visible` runs have no `Headless` session and keep the owner's bus.)
use anyhow::{anyhow, bail, Context, Result};
use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

pub struct Headless {
    cage: Child,
    bus: Child,
    bus_address: String,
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
        let (bus, bus_address) = start_bus(runtime_dir.path())?;
        let script = format!("echo \"$WAYLAND_DISPLAY $DISPLAY\" > '{}'; exec sleep 100000", info.display());
        let cage = Command::new("cage")
            .args(["--", "sh", "-c", &script])
            .env("XDG_RUNTIME_DIR", runtime_dir.path())
            .env("DBUS_SESSION_BUS_ADDRESS", &bus_address)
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
            .context("starting cage (install it, or pass --visible)");
        let cage = match cage {
            Ok(c) => c,
            Err(e) => {
                stop_group(&mut { bus });
                return Err(e);
            }
        };
        let mut session = Headless { cage, bus, bus_address, runtime_dir, wayland_display: String::new(), x_display: String::new() };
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
            ("DBUS_SESSION_BUS_ADDRESS", self.bus_address.clone()),
            ("XDG_RUNTIME_DIR", self.runtime_dir.path().display().to_string()),
            ("WAYLAND_DISPLAY", self.wayland_display.clone()),
            ("DISPLAY", self.x_display.clone()),
        ]
    }

    pub fn cage_pid(&self) -> u32 {
        self.cage.id()
    }

    pub fn bus_pid(&self) -> u32 {
        self.bus.id()
    }

    pub fn runtime_dir(&self) -> &std::path::Path {
        self.runtime_dir.path()
    }

    /// Fails if any measured pid is cage or one of its own processes (Xwayland, the placeholder
    /// client). `names` pairs each measured pid with its process name.
    pub fn check_excluded(&self, measured: &[(u32, String)]) -> Result<()> {
        let cage = self.cage_pid();
        for (pid, name) in measured {
            if *pid == cage || *pid == self.bus_pid() || name == "cage" || name.starts_with("Xwayland") {
                bail!("the measured tree includes the compositor side: {name} (pid {pid})");
            }
        }
        Ok(())
    }

    /// Stops cage and everything it started (Xwayland included), then the private bus.
    pub fn shutdown(&mut self) {
        stop_group(&mut self.cage);
        stop_group(&mut self.bus);
    }
}

/// Starts a private session bus on a socket in `dir` and returns it with its address. It leads its
/// own process group so it can be stopped as a unit.
fn start_bus(dir: &std::path::Path) -> Result<(Child, String)> {
    use std::os::unix::process::CommandExt;
    let socket = dir.join("bus");
    let mut bus = Command::new("dbus-daemon")
        .args(["--session", "--nofork", "--print-address=1"])
        .arg(format!("--address=unix:path={}", socket.display()))
        .env_remove("DBUS_SESSION_BUS_ADDRESS")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .context("starting dbus-daemon (install it, or pass --visible)")?;
    let mut line = String::new();
    let read = BufReader::new(bus.stdout.take().expect("piped")).read_line(&mut line);
    let address = line.trim().to_string();
    if read.is_err() || address.is_empty() {
        stop_group(&mut bus);
        bail!("dbus-daemon did not print its address");
    }
    Ok((bus, address))
}

/// TERM then KILL the child's whole process group, and reap it.
fn stop_group(child: &mut Child) {
    let pgid = child.id();
    let _ = Command::new("kill").args(["-TERM", &format!("-{pgid}")]).stderr(Stdio::null()).status();
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        if matches!(child.try_wait(), Ok(Some(_))) {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let _ = Command::new("kill").args(["-KILL", &format!("-{pgid}")]).stderr(Stdio::null()).status();
    let _ = child.wait();
}

impl Drop for Headless {
    fn drop(&mut self) {
        self.shutdown();
    }
}

