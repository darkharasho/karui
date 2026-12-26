//! A deep link end to end: the command `setAsDefaultProtocolClient` registers starts a second
//! `karui`, which hands the link to the first. Nothing of the user's is touched: on Linux the XDG
//! directories are temp ones; on Windows the scheme is this run's own and is removed afterwards.

#![cfg(any(target_os = "linux", windows))]

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const TIMEOUT: Duration = Duration::from_secs(60);
const KARUI: &str = env!("CARGO_BIN_EXE_karui");

/// The scheme this run registers, the temp directory it works in, and their cleanup.
struct Sandbox {
    scheme: String,
    dir: PathBuf,
}

impl Sandbox {
    fn new() -> Sandbox {
        let scheme = format!("karui-test-{}", std::process::id());
        let dir = std::env::temp_dir().join(format!("{scheme}-deep-link"));
        let _ = std::fs::remove_dir_all(&dir);
        for sub in ["data", "config", "out"] {
            std::fs::create_dir_all(dir.join(sub)).unwrap();
        }
        assert!(
            dir.is_absolute(),
            "a relative XDG directory means the real one: {dir:?}"
        );
        Sandbox { scheme, dir }
    }

    fn apply(&self, command: &mut Command) {
        command
            .env("XDG_DATA_HOME", self.dir.join("data"))
            .env("XDG_CONFIG_HOME", self.dir.join("config"))
            // userData, and so the single-instance lock, on Windows.
            .env("APPDATA", self.dir.join("config"))
            .env("LOCALAPPDATA", self.dir.join("data"))
            .env("KARUI_DEEP_LINK_SCHEME", &self.scheme)
            .env("KARUI_DEEP_LINK_OUT", self.dir.join("out"));
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        #[cfg(windows)]
        let _ = Command::new("reg")
            .args([
                "delete",
                &format!(r"HKCU\Software\Classes\{}", self.scheme),
                "/f",
            ])
            .output();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// A child that is killed if the test fails before it ends.
struct Kill(Child);

impl Drop for Kill {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

impl Kill {
    fn wait(&mut self, what: &str) -> Option<i32> {
        let deadline = Instant::now() + TIMEOUT;
        loop {
            if let Some(status) = self.0.try_wait().unwrap() {
                return status.code();
            }
            assert!(
                Instant::now() < deadline,
                "{what} did not exit within {TIMEOUT:?}"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

fn wait_for(file: &Path, first: &mut Kill) -> String {
    let deadline = Instant::now() + TIMEOUT;
    loop {
        if let Ok(text) = std::fs::read_to_string(file)
            && !text.is_empty()
        {
            return text;
        }
        if let Some(status) = first.0.try_wait().unwrap() {
            // It may have written the file just before exiting.
            return std::fs::read_to_string(file)
                .unwrap_or_else(|_| panic!("karui exited ({status}) without writing {file:?}"));
        }
        assert!(Instant::now() < deadline, "no {file:?} within {TIMEOUT:?}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// The registered command with the link in place of `%u` and `--headless` after the program (there
/// is no display in CI).
#[cfg(target_os = "linux")]
fn registered_command(sandbox: &Sandbox, url: &str) -> Command {
    let list = std::fs::read_to_string(sandbox.dir.join("config/mimeapps.list")).unwrap();
    let key = format!("x-scheme-handler/{}=", sandbox.scheme);
    let name = list
        .lines()
        .find_map(|l| l.strip_prefix(&key))
        .expect("the scheme in mimeapps.list");
    let desktop =
        std::fs::read_to_string(sandbox.dir.join("data/applications").join(name)).unwrap();
    let exec = desktop
        .lines()
        .find_map(|l| l.strip_prefix("Exec="))
        .expect("an Exec line");
    // The paths here need no escaping, so the quoted arguments split on the quotes.
    assert!(!exec.contains('\\'), "{exec}");
    let mut argv = Vec::new();
    for (i, part) in exec.split('"').enumerate() {
        if i % 2 == 1 {
            argv.push(part.to_owned());
        } else {
            argv.extend(part.split_whitespace().map(str::to_owned));
        }
    }
    assert_eq!(argv.pop().as_deref(), Some("%u"), "{exec}");
    argv.push(url.to_owned());
    let mut command = Command::new(&argv[0]);
    command.arg("--headless").args(&argv[1..]);
    command
}

#[cfg(windows)]
fn registered_command(sandbox: &Sandbox, url: &str) -> Command {
    use std::os::windows::process::CommandExt;
    let key = format!(
        r"HKCU\Software\Classes\{}\shell\open\command",
        sandbox.scheme
    );
    let out = Command::new("reg")
        .args(["query", &key, "/ve"])
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    let line = text
        .split_once("REG_SZ")
        .expect("a command in the registry")
        .1
        .lines()
        .next()
        .unwrap()
        .trim();
    let (program, rest) = line
        .strip_prefix('"')
        .and_then(|l| l.split_once('"'))
        .expect("a quoted program");
    assert!(
        rest.contains(" --app-dir \"") && rest.ends_with("\"%1\""),
        "{line}"
    );
    let mut command = Command::new(program);
    command
        .arg("--headless")
        .raw_arg(rest.trim_start().replace("%1", url));
    command
}

#[test]
fn registered_command_starts_karui_and_reaches_second_instance() {
    let sandbox = Sandbox::new();
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/deep-link");
    let mut first = Command::new(KARUI);
    first
        .args(["--headless", "--app-dir"])
        .arg(&fixture)
        .stdin(Stdio::null());
    sandbox.apply(&mut first);
    let mut first = Kill(first.spawn().expect("starting karui"));
    assert_eq!(
        wait_for(&sandbox.dir.join("out/ready.txt"), &mut first),
        "true",
        "registering"
    );

    let url = format!("{}://test/mods/1/files/2", sandbox.scheme);
    let mut second = registered_command(&sandbox, &url);
    second.stdin(Stdio::null());
    sandbox.apply(&mut second);
    let mut second = Kill(second.spawn().expect("running the registered command"));
    assert_eq!(second.wait("the second instance"), Some(0));
    assert_eq!(wait_for(&sandbox.dir.join("out/got.txt"), &mut first), url);
    assert_eq!(first.wait("the first instance"), Some(0));
}
