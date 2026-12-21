//! Checks the IPC codec (`js/shared/codec.js`) against `structuredClone`: `tests/codec/check-node.mjs`
//! runs under Node (when `node` is on PATH; `KARUI_REQUIRE_NODE=1` makes a missing one a failure)
//! and on `karui_js::Runtime`, the engine `karui-node` wraps.

use std::path::Path;
use std::process::Command;

use karui_js::{ErrorPolicy, Extension, MainEntry, OpRegistry, Runtime, RuntimeOptions};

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

/// Hands the natives to the check script, as the renderer's setup hands them to a page.
const WIRE_SETUP: &str = "globalThis.__cloneNative = { serialize: internal.ops.cloneSerialize, deserialize: internal.ops.cloneDeserialize };";

fn wire_test_extension() -> Extension {
    Extension {
        ops: OpRegistry::new(),
        sources: &[("wiretest/setup.js", WIRE_SETUP)],
        builtins: &[],
        setup: Some("wiretest/setup.js"),
    }
}

fn run_wire_check(argv: Vec<String>) -> i32 {
    let options = RuntimeOptions {
        argv,
        exec_path: std::env::current_exe().unwrap(),
        cwd: std::env::current_dir().unwrap(),
        errors: ErrorPolicy::Node,
    };
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/codec/check-wire.js");
    Runtime::with_extensions(options, vec![wire_test_extension()])
        .and_then(|mut runtime| runtime.run_main(MainEntry::File(script)))
        .expect("running the wire check")
}

#[test]
fn wire_matches_codec_on_karui_js() {
    assert_eq!(
        run_wire_check(vec![]),
        0,
        "the wire check failed (its output is above)"
    );
}

#[test]
fn wire_survives_replaced_globals() {
    assert_eq!(
        run_wire_check(vec!["globals".into()]),
        0,
        "the wire check failed (its output is above)"
    );
}
