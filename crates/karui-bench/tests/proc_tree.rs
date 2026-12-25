use karui_bench::proc_tree::spawn;
use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use sysinfo::{Pid, ProcessesToUpdate, System};

fn tree_cmd() -> Command {
    #[cfg(windows)]
    let mut c = {
        let mut c = Command::new("powershell");
        c.args(["-NoProfile", "-Command", "$p = Start-Process ping -ArgumentList '-n','600','127.0.0.1' -PassThru -WindowStyle Hidden; $p.Id; Wait-Process -Id $p.Id"]);
        c
    };
    #[cfg(not(windows))]
    let mut c = {
        let mut c = Command::new("sh");
        c.args(["-c", "sleep 600 & echo $!; wait"]);
        c
    };
    c.stdout(Stdio::piped());
    c
}

fn alive(pid: u32) -> bool {
    let mut sys = System::new();
    sys.refresh_processes(ProcessesToUpdate::All, true);
    // zombies count as dead
    sys.process(Pid::from_u32(pid)).is_some_and(|p| p.status() != sysinfo::ProcessStatus::Zombie)
}

fn start() -> (karui_bench::proc_tree::Spawned, u32) {
    let mut sp = spawn(tree_cmd()).unwrap();
    let out = sp.take_stdout().expect("piped stdout");
    let mut line = String::new();
    BufReader::new(out).read_line(&mut line).unwrap();
    let gc: u32 = line.trim().parse().unwrap();
    (sp, gc)
}

#[test]
fn kills_whole_tree() {
    let (mut sp, gc) = start();
    let parent = sp.pid();
    assert!(alive(gc));
    sp.kill_tree();
    let t = Instant::now();
    while (alive(gc) || alive(parent)) && t.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(!alive(gc), "grandchild alive");
    assert!(!alive(parent), "parent alive");
}

#[test]
fn tree_memory_counts_children() {
    let (mut sp, _gc) = start();
    let m = sp.tree_memory_mb();
    sp.kill_tree();
    assert!(m.mb > 0.0, "{}", m.mb);
    assert_eq!(m.kind, if cfg!(windows) { "private bytes" } else { "PSS" });
}

#[test]
fn dropping_kills_whole_tree() {
    let (sp, gc) = start();
    let parent = sp.pid();
    assert!(alive(gc));
    // An early `?` return drops the handle without `kill_tree`.
    drop(sp);
    let t = Instant::now();
    while (alive(gc) || alive(parent)) && t.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(!alive(gc), "grandchild alive");
    assert!(!alive(parent), "parent alive");
}

#[test]
fn killing_one_tree_leaves_another_alone() {
    let (mut killed, _) = start();
    let (mut other, other_gc) = start();
    killed.kill_tree();
    let survived = alive(other.pid()) && alive(other_gc);
    other.kill_tree();
    assert!(survived, "the other tree was signalled too");
}

/// `kill` binaries disagree on how to read a negative pid (procps-ng 4.0.4 turns
/// `kill -KILL -1730933` into `kill(-1)`), so the bench must never run one.
#[test]
fn sources_never_shell_out_to_kill() {
    fn check(dir: &std::path::Path, seen: &mut usize) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                check(&path, seen);
            } else if path.extension().is_some_and(|e| e == "rs") {
                *seen += 1;
                let text: String = std::fs::read_to_string(&path).unwrap().split_whitespace().collect();
                for bin in ["kill", "/bin/kill", "/usr/bin/kill", "pkill", "killall"] {
                    let call = format!("Command::new(\"{bin}\")");
                    assert!(!text.contains(&call), "{} has {call}; use proc_tree::signal_group", path.display());
                }
            }
        }
    }
    let mut seen = 0;
    check(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut seen);
    assert!(seen > 0, "no sources found");
}
