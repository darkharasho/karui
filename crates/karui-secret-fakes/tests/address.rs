//! The binary serves on the bus it is given, and never on the one in its environment.
#![cfg(target_os = "linux")]

use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};

use karui_secret_fakes::PrivateBus;

fn fakes() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_karui-secret-fakes"));
    // Not the desktop's bus, should it ever be used after all.
    command.env("DBUS_SESSION_BUS_ADDRESS", "unix:path=/nonexistent").arg("--kwallet");
    command
}

#[test]
fn it_refuses_to_run_without_an_address() {
    let output = fakes().stdin(Stdio::null()).output().unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success() && stderr.contains("--address"), "{stderr}");
}

#[test]
fn it_serves_at_the_address_it_is_given() {
    let dir = std::env::temp_dir().join(format!("karui-secret-fakes-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let bus = PrivateBus::start(&dir).expect("a private bus");
    let mut child = fakes()
        .args(["--address", &bus.address])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut line = String::new();
    BufReader::new(child.stdout.take().unwrap()).read_line(&mut line).unwrap();
    drop(child.stdin.take());
    assert!(child.wait().unwrap().success());
    assert_eq!(line, "ready\n");
    drop(bus);
    let _ = std::fs::remove_dir_all(&dir);
}
