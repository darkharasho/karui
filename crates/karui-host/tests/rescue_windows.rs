//! Windows: an installed app that ended twice before its window opened starts `hml-rescue.exe` the
//! third time. `no_gpu.rs` has the same for Linux. No window opens: the first two are ended while the
//! app's own code still runs, and the third doesn't get that far.
#![cfg(windows)]

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const TIMEOUT: Duration = Duration::from_secs(60);

struct Install(PathBuf);

impl Install {
    fn command(&self) -> Command {
        let mut command = Command::new(self.0.join("hml.exe"));
        command.args(["nxm://x y"]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped());
        for name in ["USERPROFILE", "APPDATA", "LOCALAPPDATA"] {
            command.env(name, self.0.join("home"));
        }
        command
    }

    fn record(&self) -> String {
        std::fs::read_to_string(self.0.join("home/karui/hml/launch.json")).unwrap_or_default()
    }
}

impl Drop for Install {
    fn drop(&mut self) {
        // The rescue program may still be ending.
        let deadline = Instant::now() + Duration::from_secs(10);
        while std::fs::remove_dir_all(&self.0).is_err() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

/// Ends the process if a test fails.
struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn wait_for(what: &str, mut is_so: impl FnMut() -> bool) {
    let deadline = Instant::now() + TIMEOUT;
    while !is_so() {
        assert!(Instant::now() < deadline, "{what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn the_third_launch_after_two_that_failed_starts_the_rescue() {
    let install = Install(std::env::temp_dir().join(format!("karui-rescue-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&install.0);
    let app = install.0.join("resources/app");
    std::fs::create_dir_all(&app).unwrap();
    std::fs::create_dir_all(install.0.join("home")).unwrap();
    std::fs::write(app.join("package.json"), r#"{"name":"hml","version":"1.0.0","main":"main.js"}"#).unwrap();
    std::fs::write(app.join("main.js"), "require('fs').writeFileSync(process.env.APPDATA + '/started', ''); for (;;);").unwrap();
    std::fs::copy(env!("CARGO_BIN_EXE_karui"), install.0.join("hml.exe")).unwrap();
    // In place of the rescue program, this test's own: it names the first switch it doesn't know.
    std::fs::copy(std::env::current_exe().unwrap(), install.0.join("hml-rescue.exe")).unwrap();

    let started: &Path = &install.0.join("home/started");
    for _ in 0..2 {
        let mut launch = Running(install.command().spawn().unwrap());
        wait_for("the app did not start", || started.is_file());
        assert!(install.record().contains(&format!("\"pid\":{}", launch.0.id())), "{}", install.record());
        assert!(launch.0.try_wait().unwrap().is_none());
        drop(launch);
        std::fs::remove_file(started).unwrap();
    }
    let third = install.command().spawn().unwrap();
    let out = third.wait_with_output().unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(3), "{stderr}");
    assert!(stderr.contains("Unrecognized option: 'rescue'"), "{stderr}");
    assert!(!started.is_file(), "the app started too");
}
