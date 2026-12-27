//! `UiEvent::GcHint {}` makes the main runtime run a shrinking GC, is not dispatched to any
//! handler, and leaves the pump running.

use std::path::PathBuf;
use std::time::Duration;

use karui_electron::{channel, run_script, AppSpec, UiCommand, UiEvent};

/// The script registers 1000 unreachable objects with a `FinalizationRegistry`: their cleanup
/// runs only after a GC, and nothing else in the script runs one. It counts `ready` events (the
/// test sends two) and, a little after the second, quits with 0 when the cleanup ran, 11 when it
/// did not, and 12 when `ready` came a different number of times.
const SCRIPT: &str = "const { app } = require('electron');\n\
    let cleaned = false;\n\
    let readies = 0;\n\
    const reg = new FinalizationRegistry(() => { cleaned = true; });\n\
    (() => { for (let i = 0; i < 1000; i++) reg.register({ i }, i); })();\n\
    app.on('ready', () => {\n\
      if (++readies < 2) return;\n\
      setTimeout(() => app.exit(readies !== 2 ? 12 : cleaned ? 0 : 11), 100);\n\
    });\n";

fn exit_code(send_hint: bool) -> i32 {
    let dir = std::env::temp_dir().join(format!("karui-gc-hint-{}-{send_hint}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let script: PathBuf = dir.join("main.js");
    std::fs::write(&script, SCRIPT).unwrap();
    let spec = AppSpec {
        app_dir: dir.clone(),
        argv: Vec::new(),
        exec_path: PathBuf::from("karui-electron-test"),
        cwd: dir.clone(),
        packaged: false,
    };
    let (port, handle) = channel(Box::new(|| {}));
    let main = std::thread::spawn(move || run_script(spec, script, port));
    let timeout = Duration::from_secs(30);
    let mut quit = None;
    while quit.is_none() {
        match handle.commands.recv_timeout(timeout).expect("a command from the main process") {
            UiCommand::Start {} => {
                handle.events.send(UiEvent::Ready {}).unwrap();
                if send_hint {
                    handle.events.send(UiEvent::GcHint {}).unwrap();
                }
                // The pump goes on after the hint: this one is dispatched.
                handle.events.send(UiEvent::Ready {}).unwrap();
            }
            UiCommand::Quit { code } => quit = Some(code),
            _ => {}
        }
    }
    drop(handle);
    let result = main.join().unwrap().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(Some(result), quit, "the exit code the script asked for");
    result
}

#[test]
fn gc_hint_collects_and_the_pump_goes_on() {
    assert_eq!(exit_code(true), 0);
}

#[test]
fn without_a_gc_hint_nothing_is_collected() {
    // The control: the cleanup does not come from some other GC.
    assert_eq!(exit_code(false), 11);
}
