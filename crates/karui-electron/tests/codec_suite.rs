//! Checks the IPC codec (`js/shared/codec.js`) against `structuredClone`: `tests/codec/check-node.mjs`
//! runs under Node (when `node` is on PATH; `KARUI_REQUIRE_NODE=1` makes a missing one a failure)
//! and on `karui_js::Runtime`, the engine `karui-node` wraps.

use std::path::Path;
use std::process::Command;

use karui_js::{ErrorPolicy, MainEntry, Runtime, RuntimeOptions};

fn script() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/codec/check-node.mjs")
}

#[test]
fn codec_matches_structured_clone_on_karui_js() {
    let options = RuntimeOptions {
        argv: vec![],
        exec_path: std::env::current_exe().unwrap(),
        cwd: std::env::current_dir().unwrap(),
        errors: ErrorPolicy::Node,
    };
    let code = Runtime::new(options)
        .and_then(|mut runtime| runtime.run_main(MainEntry::File(script())))
        .expect("running the codec check");
    assert_eq!(
        code, 0,
        "the codec check failed on karui-js (its output is above)"
    );
}

#[test]
fn codec_matches_structured_clone_on_node() {
    let required = std::env::var_os("KARUI_REQUIRE_NODE").is_some_and(|v| v == "1");
    match Command::new("node").arg("--version").output() {
        Ok(out) if out.status.success() => {
            let run = Command::new("node").arg(script()).output().unwrap();
            let stdout = String::from_utf8_lossy(&run.stdout);
            assert!(
                run.status.success(),
                "node failed:\n{stdout}\n{}",
                String::from_utf8_lossy(&run.stderr)
            );
            assert!(stdout.starts_with("ok "), "unexpected output {stdout}");
        }
        _ if required => panic!("KARUI_REQUIRE_NODE=1 but node is not available"),
        _ => eprintln!("note: node is not available; skipping the Node run"),
    }
}
