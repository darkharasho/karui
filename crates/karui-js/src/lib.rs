//! Node-style main-process JavaScript on SpiderMonkey.
//!
//! [`Runtime`] owns one JS runtime. Its built-ins are JavaScript embedded from `js/`
//! ([`JS_SOURCES`]) on top of Rust ops ([`ops`]).

// `OpError` mirrors Node's error fields by design; ops return it by value.
#![allow(clippy::result_large_err)]

mod engine;
mod event_loop;
mod extension;
mod gc;
pub mod ops;

pub use extension::{ErrorPolicy, Extension};
pub use gc::{GcKey, GcTuning, set_default_gc_tuning};

use std::path::{Component, Path, PathBuf};

use anyhow::bail;

pub use ops::child::{CHILD_ENV_SCRUB, child_env_scrub, scrub_gpu_pin};
pub use ops::without_verbatim_prefix;
pub use ops::{
    AsyncOp, HandleId, LocalBoxFuture, OpError, OpRegistry, OpState, OpValue, ResourceTable, SyncOp,
};

include!(concat!(env!("OUT_DIR"), "/js_sources.rs"));

const BOOTSTRAP: &str = "internal/bootstrap.js";

#[derive(Clone, Debug)]
pub struct RuntimeOptions {
    /// Arguments after the script (or after `-e <code>`).
    pub argv: Vec<String>,
    pub exec_path: PathBuf,
    pub cwd: PathBuf,
    /// What an uncaught exception or unhandled rejection does. Default: Node's.
    pub errors: ErrorPolicy,
}

impl RuntimeOptions {
    /// Whether a console program that a script starts gets no window on Windows, whatever its
    /// `windowsHide` says. Electron 44 embeds Node with `kHideConsoleWindows`, as a program with
    /// windows has no console to share; Node itself has one.
    fn hides_consoles(&self) -> bool {
        self.errors == ErrorPolicy::Electron
    }
}

pub enum MainEntry {
    File(PathBuf),
    Eval(String),
}

pub struct Runtime {
    engine: engine::Engine,
    cwd: PathBuf,
    /// The embedded sources plus every extension's.
    sources: Vec<(&'static str, &'static str)>,
    builtins: Vec<(&'static str, &'static str)>,
    setup: Vec<&'static str>,
    /// The first path segment (`electron/`) of every extension source.
    prefixes: Vec<String>,
}

impl Runtime {
    pub fn new(options: RuntimeOptions) -> anyhow::Result<Runtime> {
        Runtime::with_extensions(options, Vec::new())
    }

    /// A runtime with `extensions` added: their ops merged into the built-in ones (a name clash
    /// is an error), their sources embedded and their built-ins and setup scripts registered
    /// when the main script starts.
    pub fn with_extensions(
        options: RuntimeOptions,
        extensions: Vec<Extension>,
    ) -> anyhow::Result<Runtime> {
        let cwd = options.cwd.clone();
        let state = OpState::new(options);
        let mut registry = OpRegistry::builtin();
        let mut sources = JS_SOURCES.to_vec();
        let mut builtins = Vec::new();
        let mut setup = Vec::new();
        let mut prefixes = Vec::new();
        for extension in extensions {
            registry.merge(extension.ops)?;
            for &(path, source) in extension.sources {
                if sources.iter().any(|(p, _)| *p == path) {
                    bail!("extension source {path} is already embedded");
                }
                sources.push((path, source));
                if let Some((first, _)) = path.split_once('/') {
                    let prefix = format!("{first}/");
                    if !prefixes.contains(&prefix) {
                        prefixes.push(prefix);
                    }
                }
            }
            builtins.extend_from_slice(extension.builtins);
            setup.extend(extension.setup);
        }
        let engine = engine::Engine::new(registry, state)?;
        Ok(Runtime {
            engine,
            cwd,
            sources,
            builtins,
            setup,
            prefixes,
        })
    }

    /// A GC parameter of this runtime, for tests and diagnostics.
    pub fn gc_parameter(&mut self, key: GcKey) -> u32 {
        self.engine.gc_parameter(key)
    }

    /// Puts a value where extension ops can reach it (`OpState::extra`), before `run_main`.
    pub fn put_state<T: 'static>(&mut self, value: T) {
        self.engine.state().borrow_mut().put_extra(value);
    }

    /// Runs the main script, then the event loop until nothing keeps it alive, and returns the
    /// process exit code, as Node does:
    /// - when the loop is empty, `process` emits `'beforeExit'`, and the loop goes on if its
    ///   listeners scheduled more work; then it emits `'exit'`, and the code is `process.exitCode`
    ///   (13 if the main ES module's top-level `await` never settled);
    /// - `process.exit(code)` emits `'exit'` and stops JS at once;
    /// - an uncaught exception or unhandled rejection that no listener handles is printed to
    ///   stderr, emits `'exit'`, and gives exit code 1.
    ///
    /// The caller exits the process after this returns (never during), so the engine shuts down
    /// first.
    pub fn run_main(&mut self, entry: MainEntry) -> anyhow::Result<i32> {
        let cwd = OpValue::String(self.cwd.to_string_lossy().into_owned());
        let windows = OpValue::Bool(cfg!(windows));
        let extra = |entry: &mut Vec<(String, OpValue)>| {
            let pairs = self.builtins.iter().map(|(name, file)| {
                OpValue::Array(vec![
                    OpValue::String((*name).into()),
                    OpValue::String((*file).into()),
                ])
            });
            entry.push(("builtins".into(), OpValue::Array(pairs.collect())));
            let setup = self.setup.iter().map(|p| OpValue::String((*p).into()));
            entry.push(("setup".into(), OpValue::Array(setup.collect())));
            let prefixes = self.prefixes.iter().map(|p| OpValue::String(p.clone()));
            entry.push(("prefixes".into(), OpValue::Array(prefixes.collect())));
        };
        let mut entry = match entry {
            // The loader resolves the file as Node does (extensions, directories) and reads it.
            MainEntry::File(path) => OpValue::Object(vec![
                ("kind".into(), OpValue::String("file".into())),
                (
                    "filename".into(),
                    OpValue::String(resolve(&self.cwd, &path).to_string_lossy().into_owned()),
                ),
                ("cwd".into(), cwd),
                ("windows".into(), windows),
            ]),
            MainEntry::Eval(code) => OpValue::Object(vec![
                ("kind".into(), OpValue::String("eval".into())),
                ("source".into(), OpValue::String(code)),
                ("cwd".into(), cwd),
                ("windows".into(), windows),
            ]),
        };
        if let OpValue::Object(fields) = &mut entry {
            extra(fields);
        }
        let engine = &mut self.engine;
        let sources = &self.sources;
        let run = || -> Result<OpValue, engine::JsError> {
            engine.bootstrap(source_of(BOOTSTRAP), "node:internal/bootstrap", sources)?;
            engine.call_hook("runMain", entry)?;
            engine.checkpoint()?;
            loop {
                event_loop::run(engine)?;
                engine.call_hook("emitBeforeExit", OpValue::Undefined)?;
                engine.checkpoint()?;
                if !event_loop::alive(engine) {
                    break;
                }
            }
            engine.call_hook("emitExit", OpValue::Undefined)
        };
        match run() {
            Ok(OpValue::Number(code)) => Ok(code as i32),
            Ok(other) => bail!("emitExit returned {other:?}, not an exit code"),
            Err(engine::JsError::Exit(code)) => Ok(code),
            Err(engine::JsError::Uncaught { message, code }) => {
                eprintln!("{message}");
                Ok(code)
            }
        }
    }
}

fn source_of(path: &str) -> &'static str {
    JS_SOURCES
        .iter()
        .find(|(p, _)| *p == path)
        .map(|(_, s)| *s)
        .expect("embedded JS source")
}

/// `path` made absolute against `cwd` and normalised lexically, like Node's `path.resolve`.
fn resolve(cwd: &Path, path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in cwd.join(path).components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_is_lexical() {
        let cwd = Path::new("/work/dir");
        assert_eq!(
            resolve(cwd, Path::new("./a/../b.js")),
            Path::new("/work/dir/b.js")
        );
        assert_eq!(resolve(cwd, Path::new("../x.js")), Path::new("/work/x.js"));
        assert_eq!(
            resolve(cwd, Path::new("/abs/./y.js")),
            Path::new("/abs/y.js")
        );
    }

    #[test]
    fn sources_are_embedded() {
        assert!(source_of(BOOTSTRAP).contains("function bootstrap(ops, sources)"));
        assert!(JS_SOURCES.iter().any(|(p, _)| *p == "internal/console.js"));
    }
}
