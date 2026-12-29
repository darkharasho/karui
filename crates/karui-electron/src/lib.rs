//! Electron's main-process API on `karui-js`, with no web engine in it.
//!
//! The `electron` module (JavaScript under `js/`) talks to a UI through [`UiCommand`]s and
//! [`UiEvent`]s over a [`channel`]; a host implements the UI side. `karui-electron-test` runs a
//! main script against [`fake::FakeUi`].

#![allow(clippy::result_large_err)]

pub mod fake;
mod ops;
mod os_crypt;
mod port;
mod protocol;
pub mod relaunch;
mod renderer;

use std::path::PathBuf;

use anyhow::Context;
use karui_js::{ErrorPolicy, Extension, MainEntry, OpRegistry, Runtime, RuntimeOptions};

pub use karui_rescue::{app_name, default_user_data_dir};
pub use ops::app::update_wait_limit;
pub use ops::shell::{is_openable, open_external};
#[cfg(unix)]
pub use ops::single_instance::electron_holder;
pub use ops::single_instance::leave_data_folder;
#[cfg(target_os = "linux")]
pub use ops::single_instance::tell_when_refused;
#[cfg(any(test, feature = "test-support"))]
pub use ops::shell::blocked_openers;
pub use port::{channel, UiHandle, UiPort};
pub use protocol::*;
pub use renderer::{deliver_script, renderer_user_script, transport_text, RendererConfig};

include!(concat!(env!("OUT_DIR"), "/js_sources.rs"));

/// The Electron version this layer follows.
pub const ELECTRON_VERSION: &str = "44.8.0";

/// What a main process needs to know about the app it runs.
#[derive(Clone, Debug)]
pub struct AppSpec {
    pub app_dir: PathBuf,
    /// Arguments after the app directory.
    pub argv: Vec<String>,
    pub exec_path: PathBuf,
    pub cwd: PathBuf,
    /// Run as packaged Electron runs an app: `app_dir` is `resources/app`, and is not in
    /// `process.argv`.
    pub packaged: bool,
}

/// The `electron` extension for a `karui_js::Runtime`: ops, JS sources, the `electron` built-in
/// and the setup script that starts the event pump.
pub fn extension() -> Extension {
    let mut registry = OpRegistry::new();
    ops::ui::register(&mut registry);
    ops::app::register(&mut registry);
    ops::shell::register(&mut registry);
    ops::single_instance::register(&mut registry);
    ops::deep_link::register(&mut registry);
    ops::native_image::register(&mut registry);
    ops::notification::register(&mut registry);
    ops::safe_storage::register(&mut registry);
    Extension {
        ops: registry,
        sources: JS_SOURCES,
        builtins: &[("electron", "electron/index.js")],
        setup: Some("electron/setup.js"),
    }
}

/// Runs the app in `spec.app_dir`: the script named by its `package.json` `main`.
pub fn run_main_process(spec: AppSpec, port: UiPort) -> anyhow::Result<i32> {
    let manifest = spec.app_dir.join("package.json");
    let text = std::fs::read_to_string(&manifest)
        .with_context(|| format!("reading {}", manifest.display()))?;
    let json: serde_json::Value =
        serde_json::from_str(&text).with_context(|| format!("parsing {}", manifest.display()))?;
    let main = json
        .get("main")
        .and_then(|m| m.as_str())
        .unwrap_or("index.js");
    let entry = spec.app_dir.join(main);
    run(spec, entry, Some(json), port)
}

/// Runs `entry` as the main script, with no `package.json` (what `electron file.js` does, and
/// what `karui-electron-test` does with a test file): the app is named `Electron`. Returns the
/// exit code after the app quits.
pub fn run_script(spec: AppSpec, entry: PathBuf, port: UiPort) -> anyhow::Result<i32> {
    run(spec, entry, None, port)
}

fn run(
    spec: AppSpec,
    entry: PathBuf,
    manifest: Option<serde_json::Value>,
    port: UiPort,
) -> anyhow::Result<i32> {
    let options = RuntimeOptions {
        argv: spec.argv.clone(),
        exec_path: spec.exec_path.clone(),
        cwd: spec.cwd.clone(),
        errors: ErrorPolicy::Electron,
    };
    let mut runtime = Runtime::with_extensions(options, vec![extension()])?;
    ops::ui::install(&mut runtime, port);
    runtime.put_state(ops::app::AppInfo { spec, manifest });
    runtime.run_main(MainEntry::File(entry))
}
