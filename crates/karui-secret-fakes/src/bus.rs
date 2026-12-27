use std::io::{self, BufRead, BufReader};
use std::path::Path;
use std::process::{Child, Command, Stdio};

/// On PATH, or Homebrew's.
const DAEMONS: [&str; 2] = ["dbus-daemon", "/home/linuxbrew/.linuxbrew/bin/dbus-daemon"];

/// A session bus of the caller's own, stopped when dropped. Every private session in this repo's
/// tests and benches uses this one. It has no service directories, so nothing is ever activated
/// on it: a stock session config would start the desktop's real wallet, notification service or
/// portals, on the user's real files.
pub struct PrivateBus {
    daemon: Child,
    pub address: String,
}

impl PrivateBus {
    /// Whether there is a `dbus-daemon` to start.
    pub fn is_installed() -> bool {
        daemon().is_some()
    }

    /// Its configuration and socket go in `dir`.
    pub fn start(dir: &Path) -> io::Result<PrivateBus> {
        let program = daemon().ok_or_else(|| io::Error::other("dbus-daemon is not installed"))?;
        let config = dir.join("bus.conf");
        std::fs::write(
            &config,
            format!(
                "<busconfig><type>session</type><listen>unix:dir={}</listen>\
                 <auth>EXTERNAL</auth><policy context=\"default\">\
                 <allow send_destination=\"*\" eavesdrop=\"true\"/><allow eavesdrop=\"true\"/>\
                 <allow own=\"*\"/></policy></busconfig>",
                dir.display()
            ),
        )?;
        let mut daemon = Command::new(program)
            .arg(format!("--config-file={}", config.display()))
            .args(["--nofork", "--print-address=1"])
            .env_remove("DBUS_SESSION_BUS_ADDRESS")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .spawn()?;
        let stdout = daemon.stdout.take().expect("piped");
        let mut bus = PrivateBus { daemon, address: String::new() };
        BufReader::new(stdout).read_line(&mut bus.address)?;
        bus.address.truncate(bus.address.trim_end().len());
        if bus.address.is_empty() {
            return Err(io::Error::other("dbus-daemon printed no address"));
        }
        Ok(bus)
    }

    pub fn pid(&self) -> u32 {
        self.daemon.id()
    }

    pub fn stop(&mut self) {
        let _ = self.daemon.kill();
        let _ = self.daemon.wait();
    }
}

fn daemon() -> Option<&'static str> {
    DAEMONS.into_iter().find(|program| Command::new(program).arg("--version").output().is_ok())
}

impl Drop for PrivateBus {
    fn drop(&mut self) {
        self.stop();
    }
}
