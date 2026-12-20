//! Extensions: how a host adds ops, JavaScript and built-in modules to a [`Runtime`](crate::Runtime)
//! without touching this crate. `karui-electron` is the first one.

use crate::ops::OpRegistry;

/// What the main process does with an uncaught exception or an unhandled rejection.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ErrorPolicy {
    /// Node's: both end the process with exit code 1 (unless a listener handles them).
    #[default]
    Node,
    /// Electron 44's: an uncaught exception goes to a default `'uncaughtException'` listener that
    /// shows an error box (`electron.dialog.showErrorBox` when that built-in exists, else stderr)
    /// and the app keeps running; an unhandled rejection only prints
    /// `UnhandledPromiseRejectionWarning` (Node's `warn` mode).
    Electron,
}

/// Extra ops and JavaScript for one runtime.
pub struct Extension {
    /// Ops added to `ops.<name>`. A name that is already taken is a startup error.
    pub ops: OpRegistry,
    /// (path, source) pairs, added to the embedded sources. Paths are namespaced by the extension
    /// (`electron/app.js`) and must not collide with the runtime's own.
    pub sources: &'static [(&'static str, &'static str)],
    /// (module name, source path): `require(name)` loads that source as a Node-style built-in.
    pub builtins: &'static [(&'static str, &'static str)],
    /// A source path run after the bootstrap and before the main script, as an internal module
    /// (`(exports, require, module, internal)`).
    pub setup: Option<&'static str>,
}
