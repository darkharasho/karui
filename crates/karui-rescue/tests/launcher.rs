//! `hml` on Linux: it starts `hml-host`, or offers the Electron version if that can't load.
#![cfg(target_os = "linux")]

mod rig;

use std::io::Write;
use std::os::unix::process::ExitStatusExt;
use std::process::Stdio;

use rig::{Rig, Running, full, limit_files, run, stderr};

const CANNOT_LOAD: &str = "echo \"$0: /lib64/libc.so.6: version \\`GLIBC_2.99' not found (required by $0)\" >&2\nexit 1\n";

#[test]
fn a_host_that_cannot_load_gets_the_offer_on_the_first_launch() {
    let rig = Rig::new("cannot-load");
    rig.script("mount/hml-host", CANNOT_LOAD);
    let out = run(rig.command(&["nxm://x"]).env("KARUI_RESCUE_ANSWER", "quit"));
    let text = stderr(&out);
    assert_eq!(out.status.code(), Some(3), "{text}");
    assert!(text.contains("HML's new version couldn't start on this computer: "), "{text}");
    assert!(text.contains("GLIBC_2.99' not found"), "{text}");
}

/// Its program interpreter is not there: what a distribution with another libc says.
#[test]
fn a_host_without_its_loader_gets_the_offer() {
    let rig = Rig::new("no-loader");
    rig.write("mount/hml-host.new", "#!/nonexistent/ld-linux.so\n");
    let made = std::process::Command::new("chmod").arg("755").arg(rig.root.join("mount/hml-host.new")).status().unwrap();
    assert!(made.success());
    std::fs::rename(rig.root.join("mount/hml-host.new"), rig.root.join("mount/hml-host")).unwrap();
    let out = run(rig.command(&[]).env("KARUI_RESCUE_ANSWER", "quit"));
    assert_eq!(out.status.code(), Some(3), "{}", stderr(&out));
    assert!(stderr(&out).contains("HML's new version couldn't start"), "{}", stderr(&out));
}

#[test]
fn arguments_stdio_and_exit_code_pass_through() {
    let rig = Rig::new("pass-through");
    rig.script(
        "mount/hml-host",
        "[ \"$1\" = --probe ] && echo ok && exit\nread -r line\nprintf '%s|' \"$@\" \"$line\" \"$KARUI_LAUNCHER\" \"$$\"\necho problem >&2\nexit 42\n",
    );
    let args = ["--cli", "", "a b", "'\"\\ é", "--rescue"];
    // The first launch asks the host whether it loads, the second doesn't. Neither shows.
    for _ in 0..2 {
        let mut command = rig.command(&args);
        let mut child = command.stdin(Stdio::piped()).spawn().unwrap();
        child.stdin.take().unwrap().write_all(b"typed\n").unwrap();
        let id = child.id();
        let out = child.wait_with_output().unwrap();
        let expected = format!("--cli||a b|'\"\\ é|--rescue|typed|{}|{id}|", rig.launcher().display());
        assert_eq!(String::from_utf8_lossy(&out.stdout), expected);
        assert_eq!(stderr(&out), "problem\n");
        assert_eq!(out.status.code(), Some(42));
    }
}

#[test]
fn a_signal_that_ends_the_host_ends_the_launcher() {
    let rig = Rig::new("signal");
    rig.script("mount/hml-host", "[ \"$1\" = --probe ] && echo ok && exit\nkill -TERM $$\n");
    assert_eq!(run(&mut rig.command(&[])).status.signal(), Some(15));
}

#[test]
fn the_host_is_asked_once_for_each_version() {
    let rig = Rig::new("once");
    rig.script("mount/hml-host", "echo \"$1\" >> \"$ROOT/runs\"\n[ \"$1\" = --probe ] && echo ok\nexit 0\n");
    for _ in 0..2 {
        assert!(run(&mut rig.command(&["app"])).status.success());
    }
    assert_eq!(rig.read("runs"), "--probe\napp\napp\n");
    rig.set_version("1.0.1");
    assert!(run(&mut rig.command(&["app"])).status.success());
    assert_eq!(rig.read("runs"), "--probe\napp\napp\n--probe\napp\n");
}

/// The rest is there to help a host that can't start. None of it may stop one that can.
#[test]
fn a_working_host_starts_whatever_else_fails() {
    for (what, break_it) in [
        ("no place for the cache", (|rig| {
            std::fs::remove_dir(rig.root.join("cache")).unwrap();
            rig.write("cache", "a file");
        }) as fn(&Rig)),
        ("no app", |rig| std::fs::remove_dir_all(rig.root.join("mount/resources")).unwrap()),
        ("a broken state file", |rig| {
            std::fs::create_dir_all(rig.root.join("cache/karui/hml/launch.json")).unwrap();
        }),
        ("an old host that doesn't know the question", |rig| {
            rig.script("mount/hml-host", "echo started >> \"$ROOT/host\"\n");
        }),
        ("a host that never answers", |rig| {
            rig.script("mount/hml-host", "[ \"$1\" = --probe ] && exec /bin/sleep 600\necho started >> \"$ROOT/host\"\n");
        }),
    ] {
        let rig = Rig::new("robust");
        break_it(&rig);
        let out = run(&mut rig.command(&[]));
        assert!(out.status.success(), "{what}: {}", stderr(&out));
        assert!(rig.read("host").ends_with("started\n"), "{what}");
    }
}

#[test]
fn a_full_disk_stops_no_host_and_no_offer() {
    let rig = Rig::new("full-disk");
    rig.script("mount/hml-host", "[ \"$1\" = --probe ] && echo ok && exit\necho started\n");
    let out = run(limit_files(&mut rig.command(&[]), 0));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "started\n", "{}", stderr(&out));

    rig.script("mount/hml-host", CANNOT_LOAD);
    let out = run(limit_files(rig.command(&[]).env("KARUI_RESCUE_ANSWER", "quit"), 0));
    assert_eq!(out.status.code(), Some(3));
    assert!(stderr(&out).contains("GLIBC_2.99' not found"), "{}", stderr(&out));

    // Nor does a log that can't be written to.
    rig.stand_in("kdialog", "");
    assert_eq!(run(rig.command(&[]).stderr(full())).status.code(), Some(3));
    assert!(rig.read("kdialog.told").contains("GLIBC_2.99' not found"));
}

/// Nobody may be there to answer a dialog, and a script reads the output.
#[test]
fn a_command_gets_the_message_and_no_dialog() {
    let rig = Rig::new("command");
    rig.script("mount/hml-host", CANNOT_LOAD);
    rig.write("mount/resources/app-update.yml", "provider: github\nowner: someone\nrepo: hml\n");
    rig.stand_in("kdialog", "");
    rig.stand_in("xdg-open", "");
    for args in [["--cli", "games"], ["--headless", "x"]] {
        let out = run(&mut rig.command(&args));
        assert_eq!(out.status.code(), Some(3));
        assert!(out.stdout.is_empty());
        let text = stderr(&out);
        assert!(text.contains("couldn't start on this computer"), "{text}");
        assert!(text.contains("https://github.com/someone/hml/releases/latest"), "{text}");
        assert!(!text.contains("You can install"), "{text}");
    }
    assert!(!rig.exists("kdialog.told") && !rig.exists("xdg-open.told"));
}

#[test]
fn a_dialog_that_cannot_be_shown_is_followed_by_the_next() {
    let rig = Rig::new("dialogs");
    rig.script("mount/hml-host", CANNOT_LOAD);
    rig.write("mount/resources/app-update.yml", "provider: github\nowner: someone\nrepo: hml\n");
    rig.stand_in("kdialog", "kill -ABRT $$\n");
    rig.stand_in("zenity", "echo 'Gtk-WARNING: cannot open display: ' >&2\nexit 1\n");
    rig.stand_in("xmessage", "exit 1\n");
    rig.stand_in("xdg-open", "");
    let out = run(&mut rig.command(&[]));
    assert_eq!(out.status.code(), Some(3), "{}", stderr(&out));
    rig.wait_for("xmessage.told");
    assert!(rig.exists("kdialog.told") && rig.exists("zenity.told") && !rig.exists("xdg-open.told"));

    // With none left, the release page opens and the message has its address.
    for name in ["kdialog", "zenity", "xmessage"] {
        std::fs::remove_file(rig.root.join("bin").join(name)).unwrap();
    }
    let out = run(&mut rig.command(&[]));
    assert_eq!(out.status.code(), Some(3));
    let page = "https://github.com/someone/hml/releases/latest";
    assert!(stderr(&out).contains(page), "{}", stderr(&out));
    rig.wait_for("xdg-open.told");
    assert_eq!(rig.read("xdg-open.told"), format!("{page}\n"));

    // Without a display there is nothing to show either on.
    std::fs::remove_file(rig.root.join("xdg-open.told")).unwrap();
    rig.stand_in("kdialog", "");
    std::fs::remove_file(rig.root.join("kdialog.told")).ok();
    let out = Running::start(rig.command(&[]).env_remove("DISPLAY")).finish();
    assert!(stderr(&out).contains(page), "{}", stderr(&out));
    assert!(!rig.exists("kdialog.told"));
}
