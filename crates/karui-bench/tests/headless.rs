#![cfg(target_os = "linux")]
use karui_bench::headless::Headless;
use karui_bench::proc_tree::spawn;
use std::process::Command;

fn have_cage() -> bool {
    Command::new("cage").arg("-v").output().is_ok()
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
    let mut cmd = Command::new("sh");
    cmd.args(["-c", "sleep 30 & wait"]).envs(h.env());
    let mut app = spawn(cmd).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(300));
    let tree = app.tree_processes();
    assert!(tree.len() >= 2, "{tree:?}");
    h.check_excluded(&tree).unwrap();
    assert!(!tree.iter().any(|(pid, _)| *pid == h.cage_pid()));
    // And the check does fire when the compositor is in the list.
    assert!(h.check_excluded(&[(h.cage_pid(), "cage".into())]).is_err());
    app.kill_tree();
    let pid = h.cage_pid();
    h.shutdown();
    assert!(!std::path::Path::new(&format!("/proc/{pid}")).exists() || {
        let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
        stat.contains(") Z") || stat.is_empty()
    });
}
