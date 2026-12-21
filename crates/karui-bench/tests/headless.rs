#![cfg(target_os = "linux")]
use karui_bench::headless::Headless;
use karui_bench::proc_tree::spawn;
use std::process::Command;

fn have_cage() -> bool {
    Command::new("cage").arg("-v").output().is_ok() && Command::new("dbus-daemon").arg("--version").output().is_ok()
}

#[test]
fn session_serves_displays_and_stays_out_of_the_measured_tree() {
    if !have_cage() {
        eprintln!("cage not installed; skipping");
        return;
    }
    let mut h = Headless::start().unwrap();
    let env = h.env();
    assert!(env.iter().any(|(k, v)| *k == "WAYLAND_DISPLAY" && !v.is_empty()));
    assert!(env.iter().any(|(k, v)| *k == "DISPLAY" && v.starts_with(':')));
    let owner_bus = std::env::var("DBUS_SESSION_BUS_ADDRESS").ok();
    let bus_pid = h.bus_pid();
    let mut cmd = Command::new("sh");
    cmd.args(["-c", "echo \"$DBUS_SESSION_BUS_ADDRESS\" > \"$XDG_RUNTIME_DIR/seen-bus\"; sleep 30 & wait"])
        .env("DBUS_SESSION_BUS_ADDRESS", "unix:path=/owner/real/bus")
        .envs(h.env());
    let mut app = spawn(cmd).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(300));
    let seen = std::fs::read_to_string(h.runtime_dir().join("seen-bus")).unwrap();
    let seen = seen.trim();
    assert_ne!(Some(seen), owner_bus.as_deref());
    assert_ne!(seen, "unix:path=/owner/real/bus");
    let socket = seen.strip_prefix("unix:path=").unwrap_or_else(|| panic!("unexpected bus address {seen}"));
    let socket = socket.split(',').next().unwrap();
    assert!(std::path::Path::new(socket).starts_with(h.runtime_dir()), "{seen}");
    assert!(std::path::Path::new(socket).exists());
    let tree = app.tree_processes();
    assert!(tree.len() >= 2, "{tree:?}");
    h.check_excluded(&tree).unwrap();
    assert!(!tree.iter().any(|(pid, _)| *pid == h.cage_pid() || *pid == bus_pid));
    assert!(h.check_excluded(&[(bus_pid, "dbus-daemon".into())]).is_err());
    // And the check does fire when the compositor is in the list.
    assert!(h.check_excluded(&[(h.cage_pid(), "cage".into())]).is_err());
    app.kill_tree();
    let pid = h.cage_pid();
    h.shutdown();
    let stat = std::fs::read_to_string(format!("/proc/{bus_pid}/stat")).unwrap_or_default();
    assert!(stat.is_empty() || stat.contains(") Z"), "bus daemon still running: {stat}");
    assert!(!std::path::Path::new(&format!("/proc/{pid}")).exists() || {
        let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
        stat.contains(") Z") || stat.is_empty()
    });
}
