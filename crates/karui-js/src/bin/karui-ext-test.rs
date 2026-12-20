//! `karui-ext-test <file> [args…]`: `karui-node` with a test extension (one sync op, one
//! built-in module, `rustron-test-ext`) and Electron's error policy. For `tests/js/extension`.

// `OpError` mirrors Node's error fields by design; ops return it by value.
#![allow(clippy::result_large_err)]

use std::process::exit;

use karui_js::{ErrorPolicy, Extension, MainEntry, OpRegistry, OpValue, Runtime, RuntimeOptions};

fn extension() -> Extension {
    let mut ops = OpRegistry::new();
    ops.sync("testExtHello", |_, _| {
        Ok(OpValue::String("hello from extension".into()))
    });
    Extension {
        ops,
        sources: &[
            (
                "ext-test/hello.js",
                "module.exports = { hello: () => internal.ops.testExtHello() };",
            ),
            ("ext-test/setup.js", "globalThis.extensionSetupRan = true;"),
        ],
        builtins: &[("rustron-test-ext", "ext-test/hello.js")],
        setup: Some("ext-test/setup.js"),
    }
}

fn main() {
    let mut args = std::env::args_os()
        .skip(1)
        .map(|a| a.to_string_lossy().into_owned());
    let Some(file) = args.next() else {
        eprintln!("usage: karui-ext-test <file> [args…]");
        exit(9);
    };
    let options = RuntimeOptions {
        argv: args.collect(),
        exec_path: std::env::current_exe().unwrap_or_default(),
        cwd: std::env::current_dir().unwrap_or_default(),
        errors: ErrorPolicy::Electron,
    };
    let code = Runtime::with_extensions(options, vec![extension()])
        .and_then(|mut runtime| runtime.run_main(MainEntry::File(file.into())));
    match code {
        Ok(code) => exit(code),
        Err(err) => {
            eprintln!("karui-ext-test: {err:#}");
            exit(1);
        }
    }
}
