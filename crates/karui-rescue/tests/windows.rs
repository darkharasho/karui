//! `hml-rescue.exe`: the offer, and an installer from a feed on a loopback port. Nothing is
//! installed: the "installers" are this crate's own binary, which has no signature, and Node, which
//! has one and gives up on the installer's switches. The answers come from `KARUI_RESCUE_ANSWER`,
//! so no dialog opens.
#![cfg(windows)]

mod server;

use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

use base64::Engine;
use server::{Reply, Server};
use sha2::Digest;

struct Installed {
    root: PathBuf,
    server: Server,
}

impl Installed {
    fn new(test: &str, installer: &[u8]) -> Installed {
        let root = std::env::temp_dir().join(format!("karui-rescue {test} é-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for dir in ["resources/app", "local"] {
            std::fs::create_dir_all(root.join(dir)).unwrap();
        }
        let server = Server::start();
        std::fs::copy(env!("CARGO_BIN_EXE_karui-rescue"), root.join("hml-rescue.exe")).unwrap();
        std::fs::write(root.join("resources/app/package.json"), r#"{"name":"hml","version":"1.0.0"}"#).unwrap();
        std::fs::write(root.join("resources/karui-app.json"), r#"{"name":"HML"}"#).unwrap();
        std::fs::write(root.join("resources/app-update.yml"), format!("provider: generic\nurl: {}\n", server.url("/feed"))).unwrap();
        let sha512 = base64::engine::general_purpose::STANDARD.encode(sha2::Sha512::digest(installer));
        let channel = format!("version: 9.9.9\nfiles:\n  - url: setup.exe\n    sha512: {sha512}\n");
        server.on("/feed/electron.yml", Reply::ok(channel));
        server.on("/feed/setup.exe", Reply::ok(installer));
        Installed { root, server }
    }

    /// Has the installed app name `publishers`, in YAML, as who signs its updates.
    fn expect(&self, publishers: &str) {
        let yml = format!("provider: generic\nurl: {}\npublisherName: {publishers}\n", self.server.url("/feed"));
        std::fs::write(self.root.join("resources/app-update.yml"), yml).unwrap();
    }

    fn rescue(&self, answer: &str, args: &[&str]) -> Output {
        self.command(answer, args).output().unwrap()
    }

    fn command(&self, answer: &str, args: &[&str]) -> Command {
        let mut command = Command::new(self.root.join("hml-rescue.exe"));
        command.args(["--rescue", "no-gpu:no adapter"]).args(args);
        command.env("KARUI_RESCUE_ANSWER", answer).env("LOCALAPPDATA", self.root.join("local"));
        command.env("APPDATA", self.root.join("local")).stdin(Stdio::null());
        command.stdout(Stdio::piped()).stderr(Stdio::piped());
        command
    }

    fn downloads(&self) -> Vec<String> {
        let list = std::fs::read_dir(self.root.join("local/karui")).unwrap();
        let names = list.map(|entry| entry.unwrap().file_name().into_string().unwrap());
        names.filter(|name| name.contains("setup")).collect()
    }
}

impl Drop for Installed {
    fn drop(&mut self) {
        // The installer it started may still run.
        let deadline = Instant::now() + Duration::from_secs(30);
        while std::fs::remove_dir_all(&self.root).is_err() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

#[test]
fn the_offer_is_on_stderr() {
    let app = Installed::new("offer", b"");
    let out = app.rescue("quit", &[]);
    assert_eq!(out.status.code(), Some(3), "{}", stderr(&out));
    assert!(stderr(&out).contains("HML's new version couldn't start on this computer: no working graphics driver was found (no adapter). You can install the Electron version instead."), "{}", stderr(&out));
    let out = app.rescue("install", &["--", "--cli", "games"]);
    assert_eq!(out.status.code(), Some(3), "{}", stderr(&out));
    assert!(stderr(&out).contains(&app.server.url("/feed/")) && !stderr(&out).contains("You can install"), "{}", stderr(&out));
    assert!(app.server.asked().is_empty());
}

#[test]
fn an_installer_without_a_valid_signature_is_refused() {
    let unsigned = std::fs::read(env!("CARGO_BIN_EXE_karui-rescue")).unwrap();
    let app = Installed::new("unsigned", &unsigned);
    let out = app.rescue("install", &[]);
    assert_eq!(out.status.code(), Some(3), "{}", stderr(&out));
    assert!(stderr(&out).contains("no valid signature") && stderr(&out).contains(&app.server.url("/feed/")), "{}", stderr(&out));
    assert!(app.downloads().is_empty(), "{:?}", app.downloads());
}

#[test]
fn a_wrong_checksum_is_refused() {
    let app = Installed::new("checksum", b"MZ");
    app.server.on("/feed/setup.exe", Reply::ok("<html>"));
    let out = app.rescue("install", &[]);
    assert_eq!(out.status.code(), Some(3), "{}", stderr(&out));
    assert!(stderr(&out).contains("couldn't be installed"), "{}", stderr(&out));
    assert!(app.downloads().is_empty(), "{:?}", app.downloads());
}

/// Ends the process if a test fails.
struct Running(std::process::Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn the_installer_waits_for_a_running_karui() {
    let app = Installed::new("beside", &std::fs::read(env!("CARGO_BIN_EXE_karui-rescue")).unwrap());
    let other = Running(Command::new("cmd").args(["/c", "pause"]).stdin(Stdio::piped()).stdout(Stdio::null()).spawn().unwrap());
    let created = serde_json::to_value(karui_rescue::old_app::Process::running(other.0.id()).unwrap()).unwrap()["started"].clone();
    std::fs::create_dir_all(app.root.join("local/hml")).unwrap();
    std::fs::write(app.root.join("local/hml/KaruiSingleton"), format!("1 token {} {created}", other.0.id())).unwrap();
    let mut rescue = Running(app.command("install", &[]).spawn().unwrap());
    let deadline = Instant::now() + Duration::from_secs(20);
    while !app.server.asked().iter().any(|path| path.contains("setup.exe")) {
        assert!(Instant::now() < deadline, "no download");
        std::thread::sleep(Duration::from_millis(20));
    }
    // Long enough for a rescue that doesn't wait to refuse the installer, which has no signature.
    std::thread::sleep(Duration::from_secs(2));
    assert!(rescue.0.try_wait().unwrap().is_none(), "it did not wait");
    drop(other);
    assert_eq!(rescue.0.wait().unwrap().code(), Some(3));
}

#[test]
fn nothing_is_installed_beside_a_running_electron() {
    use std::os::windows::fs::OpenOptionsExt;
    let app = Installed::new("electron", &std::fs::read(env!("CARGO_BIN_EXE_karui-rescue")).unwrap());
    std::fs::create_dir_all(app.root.join("local/hml")).unwrap();
    // As Chromium opens it: others may read.
    let held = std::fs::OpenOptions::new().write(true).create(true).truncate(true).share_mode(1).open(app.root.join("local/hml/lockfile")).unwrap();
    let out = app.rescue("install", &[]);
    drop(held);
    assert_eq!(out.status.code(), Some(3));
    assert!(stderr(&out).contains("HML is still running"), "{}", stderr(&out));
    assert!(app.downloads().is_empty(), "{:?}", app.downloads());
}

fn node() -> Option<PathBuf> {
    let path = std::env::var_os("PATH").unwrap();
    let node = std::env::split_paths(&path).map(|dir| dir.join("node.exe")).find(|file| file.is_file());
    if node.is_none() {
        println!("SKIPPED: Node is not on PATH");
    }
    node
}

/// The subject of the certificate `program` is signed with, and its `CN`, by .NET. Never print them.
fn signer(program: &Path) -> [String; 2] {
    let script = "[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false); \
        $signer = (Get-AuthenticodeSignature -LiteralPath $env:PROGRAM).SignerCertificate; \
        ConvertTo-Json -Compress @($signer.Subject, $signer.GetNameInfo('SimpleName', $false))";
    let mut powershell = Command::new("powershell.exe");
    // PowerShell 7's modules, which it can name, don't load in this one.
    powershell.args(["-NoProfile", "-NonInteractive", "-Command", script]).env("PROGRAM", program).env_remove("PSModulePath");
    let names: Option<[String; 2]> = serde_json::from_slice(&powershell.output().unwrap().stdout).ok();
    names.filter(|names| names.iter().all(|name| !name.is_empty())).expect("PowerShell names no signer")
}

#[test]
fn an_installer_by_who_the_app_names_is_started() {
    let Some(node) = node() else { return };
    let names = signer(&node);
    for (test, name) in ["whole name", "plain name"].into_iter().zip(&names) {
        // Each its own: the last installer's file can still be in use.
        let app = Installed::new(test, &std::fs::read(&node).unwrap());
        // JSON's texts and lists are YAML's too.
        app.expect(&serde_json::json!(["Somebody else", name]).to_string());
        let out = app.rescue("install", &[]);
        let said = stderr(&out);
        assert!(!names.iter().any(|name| said.contains(name)) && !said.contains("Somebody else"), "a name is in the output");
        assert_eq!(out.status.code(), Some(0), "{said}");
        assert!(said.contains("--updated"), "{said}");
        assert_eq!(app.downloads(), ["hml-electron-setup.exe"]);
    }
}

#[test]
fn an_installer_by_somebody_else_is_refused() {
    let Some(node) = node() else { return };
    let app = Installed::new("other", &std::fs::read(&node).unwrap());
    let names = signer(&node);
    for (publishers, problem) in [
        ("Example", "the installer is signed by somebody else"),
        ("[Example, 'CN=Example, O=Example']", "the installer is signed by somebody else"),
        ("[]", "the installer is signed by somebody else"),
        ("[Example, 1]", "app-update.yml has a strange publisherName"),
    ] {
        app.expect(publishers);
        let out = app.rescue("install", &[]);
        let said = stderr(&out);
        assert!(!names.iter().any(|name| said.contains(name)) && !said.contains("Example"), "a name is in the output");
        assert_eq!(out.status.code(), Some(3), "{said}");
        assert!(said.contains(problem) && said.contains(&app.server.url("/feed/")), "{said}");
        assert!(!said.contains("--updated"), "it was started: {said}");
        assert!(app.downloads().is_empty(), "{:?}", app.downloads());
    }
}

#[test]
fn a_signed_installer_is_started_as_an_update() {
    let Some(node) = node() else { return };
    let app = Installed::new("signed", &std::fs::read(node).unwrap());
    let started = Instant::now();
    let out = app.rescue("install", &["--after", "4294967292"]);
    assert_eq!(out.status.code(), Some(0), "{}", stderr(&out));
    // Node names itself and the switch it doesn't know.
    assert!(stderr(&out).contains("--updated"), "{}", stderr(&out));
    assert_eq!(app.downloads(), ["hml-electron-setup.exe"]);
    assert!(started.elapsed() < Duration::from_secs(25), "it waited for a process that isn't there");
}
