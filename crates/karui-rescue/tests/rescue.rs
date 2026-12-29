//! Going back to Electron: a feed on a loopback port, and a shell script as the Electron AppImage.
#![cfg(target_os = "linux")]

mod rig;
mod server;

use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::ExitStatusExt;
use std::path::PathBuf;
use std::process::{Command, Output};

use base64::Engine;
use rig::{Rig, Running, full, is_executable, limit_files, run, stderr};
use server::{Reply, Server};
use sha2::Digest;

/// What a `hml --rescue no-gpu:…` is asked with.
const NO_GPU: [&str; 4] = ["--rescue", "no-gpu:no adapter", "--", "nxm://a b"];
const ELECTRON: &str = "#!/bin/sh\nprintf '%s|' \"$0\" \"$@\" \"$$\" \"$APPIMAGE_SILENT_INSTALL$KARUI_RESCUE_ANSWER$APPDIR\" > \"$ROOT/electron.new\"\n/bin/mv \"$ROOT/electron.new\" \"$ROOT/electron\"\nexit 7\n";
const FILE: &str = "/feed/hml-electron-9.9.9.AppImage";
const OLD: &str = "the installed KarUI version";

struct Installed {
    rig: Rig,
    server: Server,
    appimage: PathBuf,
}

fn sha512(data: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(sha2::Sha512::digest(data))
}

impl Installed {
    fn new(test: &str) -> Installed {
        let (rig, server) = (Rig::new(test), Server::start());
        // A version in the name, which electron-updater would replace.
        let appimage = rig.root.join("apps/My 'HML' \"1.12.3\".AppImage");
        std::fs::write(&appimage, OLD).unwrap();
        rig.write("mount/resources/app-update.yml", &format!("provider: generic\nurl: {}\nchannel: karui\n", server.url("/feed")));
        let installed = Installed { rig, server, appimage };
        installed.publish(ELECTRON.as_bytes(), &sha512(ELECTRON.as_bytes()));
        // GitHub's files are on another server, too.
        installed.server.on(FILE, Reply::redirect("/storage?file=1"));
        installed.server.on("/storage?file=1", Reply::ok(ELECTRON));
        installed
    }

    fn publish(&self, file: &[u8], sha512: &str) {
        let name = FILE.rsplit('/').next().unwrap();
        let text = format!(
            "version: 9.9.9\nfiles:\n  - url: {name}\n    sha512: {sha512}\n    size: {}\npath: {name}\nsha512: {sha512}\n",
            file.len()
        );
        self.server.on("/feed/electron-linux.yml", Reply::ok(text));
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = self.rig.command(args);
        command.env("APPIMAGE", &self.appimage).env("APPDIR", self.rig.root.join("mount"));
        command
    }

    fn accept(&self) -> Output {
        run(self.command(&NO_GPU).env("KARUI_RESCUE_ANSWER", "install"))
    }

    /// The names in the AppImage's folder.
    fn files(&self) -> Vec<String> {
        let list = std::fs::read_dir(self.appimage.parent().unwrap()).unwrap();
        list.map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect()
    }

    /// Nothing was installed, started or left behind, and the user knows where to get it.
    fn assert_untouched(&self, out: &Output) {
        let text = stderr(out);
        assert_eq!(out.status.code(), Some(3), "{text}");
        assert_eq!(std::fs::read_to_string(&self.appimage).unwrap(), OLD, "{text}");
        assert_eq!(self.files().len(), 1, "{:?}", self.files());
        assert!(!self.rig.exists("electron"), "{text}");
    }

    fn assert_refused(&self, out: &Output) {
        self.assert_untouched(out);
        let text = stderr(out);
        assert!(text.contains("couldn't be installed") && text.contains(&self.server.url("/feed")), "{text}");
    }
}

#[test]
fn accepting_replaces_the_appimage_and_starts_it() {
    let app = Installed::new("accept");
    let mut command = app.command(&NO_GPU);
    let child = Running::start(command.env("KARUI_RESCUE_ANSWER", "install").env("APPIMAGE_SILENT_INSTALL", "true"));
    let id = child.id();
    let out = child.finish();
    let text = stderr(&out);
    // The rescue became it, so nothing of KarUI is left: same process, its exit code.
    assert_eq!(out.status.code(), Some(7), "{text}");
    assert_eq!(app.rig.read("electron"), format!("{}|nxm://a b|{id}||", app.appimage.display()));
    assert_eq!(std::fs::read_to_string(&app.appimage).unwrap(), ELECTRON);
    assert!(is_executable(&app.appimage));
    assert_eq!(app.files(), ["My 'HML' \"1.12.3\".AppImage"]);
    assert!(text.contains("Downloading the Electron version of HML…"), "{text}");
}

#[test]
fn a_wrong_checksum_leaves_the_installed_file_untouched() {
    let app = Installed::new("checksum");
    app.publish(ELECTRON.as_bytes(), &sha512(b"something else"));
    app.assert_refused(&app.accept());
    app.publish(ELECTRON.as_bytes(), "bm90IGEgY2hlY2tzdW0=");
    app.assert_refused(&app.accept());
}

#[test]
fn an_html_answer_is_refused() {
    let app = Installed::new("html");
    let page = "<!DOCTYPE html>\n<html><body>Sign in to the network: please</body></html>\n";
    app.server.on(FILE, Reply::ok(page));
    app.assert_refused(&app.accept());
    app.server.on("/feed/electron-linux.yml", Reply::ok(page));
    app.assert_refused(&app.accept());
}

#[test]
fn a_dropped_download_leaves_the_installed_file_untouched() {
    let app = Installed::new("dropped");
    let half = ELECTRON.len() / 2;
    let dropped = Reply { length: Some(ELECTRON.len()), ..Reply::ok(&ELECTRON[..half]) };
    app.server.on(FILE, dropped);
    app.assert_refused(&app.accept());
}

#[test]
fn a_file_longer_than_the_feed_says_is_refused() {
    let app = Installed::new("longer");
    app.server.on(FILE, Reply::ok(format!("{ELECTRON}#")));
    let out = app.accept();
    app.assert_refused(&out);
    assert!(stderr(&out).contains("larger"), "{}", stderr(&out));
}

#[test]
fn a_read_only_folder_fails_with_the_release_address() {
    let app = Installed::new("read-only");
    let folder = app.appimage.parent().unwrap();
    std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o555)).unwrap();
    let out = app.accept();
    std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o755)).unwrap();
    app.assert_refused(&out);
    // Found out before 130 MB were downloaded.
    assert!(!app.server.asked().contains(&FILE.to_owned()));
}

/// Every path here has both; this one's AppImage also starts with a dash.
#[test]
fn a_path_with_spaces_and_quotes_works() {
    let mut app = Installed::new("path");
    app.appimage = app.rig.root.join("apps/- $HOME;\n`x` \"é\"");
    std::fs::rename(app.rig.root.join("apps/My 'HML' \"1.12.3\".AppImage"), &app.appimage).unwrap();
    assert_eq!(app.accept().status.code(), Some(7));
    assert_eq!(app.rig.read("electron").split('|').next(), app.appimage.to_str());
}

/// The feed names the file. Only the installed AppImage's own path is ever written.
#[test]
fn the_feeds_file_name_decides_no_path() {
    let app = Installed::new("name");
    let hash = sha512(ELECTRON.as_bytes());
    app.server.on("/evil.AppImage", Reply::ok(ELECTRON));
    app.server.on(
        "/feed/electron-linux.yml",
        Reply::ok(format!("version: 9.9.9\nfiles:\n  - url: ../../../evil.AppImage\n    sha512: {hash}\n")),
    );
    assert_eq!(app.accept().status.code(), Some(7));
    assert_eq!(app.files(), ["My 'HML' \"1.12.3\".AppImage"]);
}

#[test]
fn a_crowd_of_answers_quits_or_tries_again() {
    let app = Installed::new("answers");
    let answer = |reason: &str, answer: &str| {
        run(app.command(&["--rescue", reason, "--", "a b"]).env("KARUI_RESCUE_ANSWER", answer))
    };
    app.assert_untouched(&answer("no-gpu:x", "quit"));
    app.assert_untouched(&answer("keeps-failing", "quit"));
    // It wasn't offered.
    app.assert_untouched(&answer("no-gpu:x", "try-again"));
    assert!(!app.rig.exists("host"));

    // Two failures are on record; trying again starts at none.
    let record = r#"{"build":"","failed":2,"running":[]}"#;
    std::fs::create_dir_all(app.rig.root.join("cache/karui/hml")).unwrap();
    app.rig.write("cache/karui/hml/launch.json", record);
    let out = answer("keeps-failing", "try-again");
    assert!(out.status.success(), "{}", stderr(&out));
    assert_eq!(app.rig.read("host"), "started\n");
    assert!(app.rig.read("cache/karui/hml/launch.json").contains(r#""failed":0"#));
}

/// It is the same app in the same AppImage, which it needs to know to update and to register itself.
#[test]
fn trying_again_keeps_the_environment() {
    let app = Installed::new("same");
    let names = ["APPIMAGE", "APPDIR", "PATH", "LD_LIBRARY_PATH", "XDG_DATA_DIRS", "ARGV0", "OWD", "APPIMAGE_SILENT_INSTALL"];
    let seen: String = names.iter().map(|name| format!("printf '%s\\n' \"${name}\" >> \"$ROOT/env\"\n")).collect();
    let host = format!("[ \"$1\" = --probe ] && echo ok && exit\n{seen}printf '%s\\n' \"${{KARUI_RESCUE_ANSWER-none}}\" \"$@\" >> \"$ROOT/env\"\n");
    app.rig.script("mount/hml-host", &host);
    let mount = app.rig.root.join("mount");
    let list = format!("{}:{}", mount.display(), app.rig.root.join("bin").display());
    let mut command = app.command(&["--rescue", "keeps-failing", "--", "a b"]);
    for name in &names[2..5] {
        command.env(name, &list);
    }
    command.env("ARGV0", "./HML").env("OWD", "/somewhere").env("APPIMAGE_SILENT_INSTALL", "true");
    let out = run(command.env("KARUI_RESCUE_ANSWER", "try-again"));
    assert!(out.status.success(), "{}", stderr(&out));
    let expected = format!("{}\n{}\n{list}\n{list}\n{list}\n./HML\n/somewhere\ntrue\nnone\na b\n", app.appimage.display(), mount.display());
    assert_eq!(app.rig.read("env"), expected);
}

/// A log on a full disk must not cost the user the way back.
#[test]
fn an_unwritable_stderr_stops_nothing() {
    let app = Installed::new("dev-full");
    app.rig.stand_in("kdialog", "case \"$*\" in *--error*) /bin/mv \"$ROOT/kdialog.told\" \"$ROOT/error\" ;; esac\nexit 1\n");
    let out = run(app.command(&["--rescue", "keeps-failing"]).stderr(full()));
    assert_eq!(out.status.code(), Some(0), "try again");
    assert!(app.rig.read("kdialog.told").contains("Try again"));
    assert_eq!(app.rig.read("host"), "started\n");

    // Accepted, and it fails.
    // The download's window, which stays open: `kdialog` would end at once, and that is its Cancel.
    app.rig.stand_in("zenity", "exec /bin/sleep 600\n");
    app.publish(ELECTRON.as_bytes(), &sha512(b"something else"));
    app.rig.stand_in("kdialog", "case \"$*\" in *--error*) /bin/mv \"$ROOT/kdialog.told\" \"$ROOT/error\" ;; esac\n");
    app.assert_untouched(&run(app.command(&NO_GPU).stderr(full())));
    app.rig.wait_for("error");
    assert!(app.rig.read("error").contains("couldn't be installed"), "{}", app.rig.read("error"));

    // It works all the way, too.
    app.publish(ELECTRON.as_bytes(), &sha512(ELECTRON.as_bytes()));
    let out = run(app.command(&NO_GPU).stderr(full()));
    assert_eq!(out.status.code(), Some(7));
}

/// The end of the session, or of the terminal it was started from.
#[test]
fn a_signal_during_the_download_leaves_nothing() {
    for signal in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP] {
        let app = stalled(&format!("signal-{signal}"), "");
        let rescue = Running::start(app.command(&NO_GPU).env("KARUI_RESCUE_ANSWER", "install"));
        app.rig.wait_for("halfway");
        assert_eq!(app.files().len(), 2, "{:?}", app.files());
        // SAFETY: a plain call, to a child that has not been waited for.
        unsafe { libc::kill(rescue.id() as i32, signal) };
        let out = rescue.finish();
        assert_eq!(out.status.signal(), Some(signal), "{}", stderr(&out));
        assert_eq!(app.files(), ["My 'HML' \"1.12.3\".AppImage"], "{signal}");
        assert_eq!(std::fs::read_to_string(&app.appimage).unwrap(), OLD);
    }
}

/// Writing fails halfway, as it does on a full disk.
#[test]
fn a_full_disk_leaves_the_installed_file_untouched() {
    const ROOM: u64 = 64 * 1024;
    let app = Installed::new("full-disk");
    let large = format!("{ELECTRON}{}", "#".repeat(4 * ROOM as usize));
    app.server.on(FILE, Reply::ok(large.as_str()));
    app.publish(large.as_bytes(), &sha512(large.as_bytes()));
    let mut command = app.command(&NO_GPU);
    let out = run(limit_files(command.env("KARUI_RESCUE_ANSWER", "install"), ROOM));
    app.assert_refused(&out);
    assert!(stderr(&out).contains("writing the download: File too large"), "{}", stderr(&out));
    // With room it is the same release that is installed.
    assert_eq!(app.accept().status.code(), Some(7));
}

/// It is installed all the same, and nothing else tells the user that the next start will work.
#[test]
fn a_new_version_that_does_not_start_is_said_to_be_installed() {
    let app = Installed::new("not-started");
    let broken = "#!/nonexistent/loader\n";
    app.server.on(FILE, Reply::ok(broken));
    app.publish(broken.as_bytes(), &sha512(broken.as_bytes()));
    // The download's window, which stays open: `kdialog` would end at once, and that is its Cancel.
    app.rig.stand_in("zenity", "exec /bin/sleep 600\n");
    app.rig.stand_in("kdialog", "case \"$*\" in *--error*) /bin/mv \"$ROOT/kdialog.told\" \"$ROOT/error\" ;; esac\n");
    let out = run(&mut app.command(&NO_GPU));
    assert_eq!(out.status.code(), Some(3), "{}", stderr(&out));
    assert_eq!(std::fs::read_to_string(&app.appimage).unwrap(), broken);
    app.rig.wait_for("error");
    let told = app.rig.read("error");
    assert!(told.contains("The Electron version of HML is installed") && told.contains("Start HML again"), "{told}");
}

/// A message whose dialog program crashes is shown by the next one.
#[test]
fn a_message_is_followed_by_the_next_dialog_only_if_it_was_not_shown() {
    let app = Installed::new("tell");
    app.publish(ELECTRON.as_bytes(), &sha512(b"something else"));
    app.rig.stand_in("kdialog", "case \"$*\" in *--error*) kill -ABRT $$ ;; esac\n");
    app.rig.stand_in("zenity", "case \"$*\" in *--error*) echo 'cannot open display' >&2 ; exit 1 ;; esac\nexec /bin/sleep 600\n");
    // Stays open after the rescue has ended, and may still complain about something then.
    app.rig.stand_in("xmessage", "while [ ! -e \"$ROOT/close\" ]; do /bin/sleep 0.02; done\necho warning >&2 && echo > \"$ROOT/closed\"\n");
    app.assert_refused(&run(&mut app.command(&NO_GPU)));
    app.rig.wait_for("xmessage.told");
    assert!(app.rig.read("xmessage.told").contains("couldn't be installed"));
    assert!(!app.rig.exists("closed"));
    app.rig.write("close", "");
    app.rig.wait_for("closed");

    app.rig.stand_in("kdialog", "");
    std::fs::remove_file(app.rig.root.join("xmessage.told")).unwrap();
    app.assert_refused(&run(&mut app.command(&NO_GPU)));
    assert!(!app.rig.exists("xmessage.told"));
}

#[test]
fn the_dialog_says_what_happened() {
    let app = Installed::new("copy");
    app.rig.stand_in("kdialog", "exit 1\n");
    app.assert_untouched(&run(&mut app.command(&NO_GPU)));
    let told = app.rig.read("kdialog.told");
    let lines: Vec<&str> = told.lines().collect();
    assert!(lines.contains(&"HML can't start"), "{told}");
    assert!(lines.contains(&"Install the Electron version") && lines.contains(&"Quit"), "{told}");
    assert!(!lines.contains(&"Try again"), "{told}");
    let text = lines.iter().find(|line| line.starts_with("HML's new version")).unwrap();
    assert!(text.starts_with("HML's new version couldn't start on this computer: "), "{text}");
    assert!(text.ends_with(". You can install the Electron version instead. Your mods and settings are kept."), "{text}");

    app.rig.stand_in("kdialog", "exit 2\n");
    app.assert_untouched(&run(&mut app.command(&["--rescue", "keeps-failing"])));
    assert!(app.rig.read("kdialog.told").lines().any(|line| line == "Try again"));
}

/// An unpacked app has no AppImage to replace, and one inherited from another app is not its own.
#[test]
fn without_an_appimage_of_its_own_only_the_address_is_given() {
    let app = Installed::new("unpacked");
    app.rig.stand_in("kdialog", "");
    let elsewhere = app.rig.root.join("bin");
    for appdir in [None, Some(&elsewhere)] {
        let mut command = app.command(&NO_GPU);
        command.env_remove("APPDIR");
        if let Some(dir) = appdir {
            command.env("APPDIR", dir);
        }
        let out = run(&mut command);
        app.assert_untouched(&out);
        let told = app.rig.read("kdialog.told");
        assert!(told.contains(&app.server.url("/feed")), "{told}");
        assert!(!told.contains("nstall the Electron version"), "{told}");
        assert_eq!(stderr(&out).matches("couldn't start").count(), 1, "{}", stderr(&out));
    }
}

/// With `zenity` as given and an offer that was accepted, a download that stops halfway.
fn stalled(test: &str, zenity: &str) -> Installed {
    let app = Installed::new(test);
    app.server.on(FILE, Reply { stall: Some(app.rig.root.join("halfway")), ..Reply::ok(ELECTRON) });
    app.rig.stand_in("kdialog", "");
    app.rig.stand_in("zenity", zenity);
    app
}

const UNTIL_HALFWAY: &str = "while [ ! -e \"$ROOT/halfway\" ]; do /bin/sleep 0.02; done\n";

#[test]
fn cancel_ends_the_download_and_leaves_nothing() {
    let app = stalled("cancel", &format!("{UNTIL_HALFWAY}exit 1\n"));
    let out = run(&mut app.command(&NO_GPU));
    app.assert_untouched(&out);
    let told = app.rig.read("zenity.told");
    assert!(told.contains("--progress") && told.contains("Downloading the Electron version of HML…"), "{told}");
    // The user asked for it: no failure to report.
    assert!(!stderr(&out).contains("couldn't be installed"), "{}", stderr(&out));
}

#[test]
fn a_progress_window_that_cannot_open_does_not_stop_the_download() {
    let app = Installed::new("no-window");
    app.rig.stand_in("kdialog", "case \"$*\" in *Downloading*) kill -ABRT $$ ;; esac\n");
    app.rig.stand_in("zenity", "echo 'Failed to open display' >&2\nexit 1\n");
    let out = run(&mut app.command(&NO_GPU));
    assert_eq!(out.status.code(), Some(7), "{}", stderr(&out));
    assert!(stderr(&out).contains("Downloading the Electron version of HML…"));
}

#[test]
fn a_failure_is_shown_with_the_address() {
    let app = Installed::new("shown");
    app.publish(ELECTRON.as_bytes(), &sha512(b"something else"));
    app.rig.stand_in("kdialog", "case \"$*\" in *--error*) /bin/mv \"$ROOT/kdialog.told\" \"$ROOT/error\" ;; esac\n");
    app.rig.stand_in("zenity", "exec /bin/sleep 600\n");
    app.assert_refused(&run(&mut app.command(&NO_GPU)));
    app.rig.wait_for("error");
    assert!(app.rig.read("error").contains(&app.server.url("/feed")));
}

#[test]
fn a_second_launch_during_the_download_starts_nothing() {
    let app = stalled("second", "while [ ! -e \"$ROOT/cancel\" ]; do /bin/sleep 0.02; done\nexit 1\n");
    let first = Running::start(&mut app.command(&NO_GPU));
    app.rig.wait_for("halfway");
    for args in [&["nxm://x"][..], &["--cli", "games"], &NO_GPU] {
        let out = run(app.command(args).env("KARUI_RESCUE_ANSWER", "install"));
        assert_eq!(out.status.code(), Some(3), "{args:?}: {}", stderr(&out));
        assert!(stderr(&out).contains("already"), "{args:?}: {}", stderr(&out));
    }
    assert!(!app.rig.exists("host") && !app.rig.exists("electron"));
    assert_eq!(app.server.asked().iter().filter(|path| *path == FILE).count(), 1);
    app.rig.write("cancel", "");
    app.assert_untouched(&first.finish());
    // Over, so HML may start again.
    assert!(run(&mut app.command(&[])).status.success());
    assert_eq!(app.rig.read("host"), "started\n");
}

/// Not a test: another process of the app, which has the data folder in `KARUI_TEST_HOLD` as
/// Chromium does, until its input ends.
#[test]
fn stand_in_for_hml() {
    let Some(folder) = std::env::var_os("KARUI_TEST_HOLD").map(PathBuf::from) else { return };
    let socket = folder.join("socket");
    let _listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
    std::os::unix::fs::symlink(&socket, folder.join("SingletonSocket")).unwrap();
    std::os::unix::fs::symlink(format!("host-{}", std::process::id()), folder.join("SingletonLock")).unwrap();
    std::fs::write(folder.join("holding"), "").unwrap();
    let _ = std::io::stdin().read_line(&mut String::new());
}

/// Both would use one data folder, and lose the secrets in it.
#[test]
fn electron_is_not_installed_or_started_beside_a_running_app() {
    let app = Installed::new("beside");
    // A short path: a socket's can't be longer than 107 bytes.
    let folder = std::env::temp_dir().join(format!("krt-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    std::os::unix::fs::symlink(&folder, app.rig.root.join("config/hml")).unwrap();
    let mut hold = Command::new(std::env::current_exe().unwrap());
    hold.args(["stand_in_for_hml", "--exact"]).env("KARUI_TEST_HOLD", &folder);
    let mut other = hold.stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::null()).spawn().unwrap();
    app.rig.wait_for("config/hml/holding");

    let rescue = Running::start(app.command(&NO_GPU).env("KARUI_RESCUE_ANSWER", "install"));
    let part = format!(".My 'HML' \"1.12.3\".AppImage.karui-{}", rescue.id());
    let deadline = std::time::Instant::now() + rig::TIMEOUT;
    let is_complete = || std::fs::metadata(app.appimage.with_file_name(&part)).is_ok_and(|file| file.len() == ELECTRON.len() as u64);
    while !is_complete() {
        assert!(std::time::Instant::now() < deadline, "nothing was downloaded");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    // Long enough for one that doesn't wait to show itself.
    std::thread::sleep(std::time::Duration::from_millis(500));
    assert_eq!(std::fs::read_to_string(&app.appimage).unwrap(), OLD);
    assert!(!app.rig.exists("electron"));
    drop(other.stdin.take());
    other.wait().unwrap();
    assert_eq!(rescue.finish().status.code(), Some(7));
    assert!(app.rig.exists("electron"));
    std::fs::remove_dir_all(&folder).unwrap();
}

/// What a rescue that was killed left behind goes with the next one.
#[test]
fn an_abandoned_download_is_cleaned_up() {
    let app = Installed::new("abandoned");
    let file = app.appimage.file_name().unwrap().to_str().unwrap();
    // Above the largest process number there is.
    let abandoned = app.appimage.with_file_name(format!(".{file}.karui-4194999"));
    std::fs::write(&abandoned, "half").unwrap();
    assert_eq!(app.accept().status.code(), Some(7));
    assert!(!abandoned.exists());
}
