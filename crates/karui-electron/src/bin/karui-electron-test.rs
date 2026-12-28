//! `karui-electron-test <main.js | app-dir> [args…]`: runs a main-process script, or the app in
//! a directory (its `package.json` `main`), with the `electron` module against the fake UI. For
//! `tests/electron`.

use std::process::exit;

use karui_electron::{channel, fake::FakeUi, run_main_process, run_script, AppSpec};

fn main() {
    karui_electron::relaunch::run_if_waiting();
    let mut args = std::env::args_os()
        .skip(1)
        .map(|a| a.to_string_lossy().into_owned());
    let Some(script) = args.next() else {
        eprintln!("usage: karui-electron-test <main.js> [args…]");
        exit(9);
    };
    let cwd = std::env::current_dir().unwrap_or_default();
    let target = cwd.join(script);
    let is_dir = target.is_dir();
    let spec = AppSpec {
        app_dir: if is_dir {
            target.clone()
        } else {
            target.parent().map(|p| p.to_path_buf()).unwrap_or_default()
        },
        argv: args.collect(),
        exec_path: std::env::current_exe().unwrap_or_default(),
        cwd,
        packaged: false,
    };
    let (port, handle) = channel(Box::new(|| {}));
    let ui = FakeUi::spawn(handle);
    let result = if is_dir {
        run_main_process(spec, port)
    } else {
        run_script(spec, target, port)
    };
    // The fake UI ends its pages (and their JS engines) before the process exits.
    let _ = ui.join();
    karui_electron::leave_data_folder();
    match result {
        Ok(code) => exit(code),
        Err(err) => {
            eprintln!("karui-electron-test: {err:#}");
            exit(1);
        }
    }
}
