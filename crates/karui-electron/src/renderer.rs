//! The renderer runtime as a user script, and the transport helpers a host needs.
//!
//! [`renderer_user_script`] returns one script to run in a page before any page script (decision
//! D5): it bundles `js/shared/codec.js`, `js/shared/wire.js` and `js/renderer/*`, the window's preload and its config.
//! Messages leave the page as a `console.log` line [`transport_text`] recognises; messages enter
//! through [`deliver_script`].

use std::path::PathBuf;

use crate::JS_SOURCES;

/// What the runtime needs to know about one window's page.
#[derive(Clone, Debug)]
pub struct RendererConfig {
    /// A secret per window: only console lines and deliveries carrying it are IPC.
    pub nonce: String,
    pub web_contents_id: u32,
    /// The preload's path and source.
    pub preload: Option<(PathBuf, String)>,
    /// `process.platform` in the preload (`linux`, `win32`, `darwin`).
    pub platform: &'static str,
    /// A frameless window: the runtime turns `drag` regions into window moves (decision D8).
    pub frameless: bool,
}

/// The modules the user script bundles, in no particular order (they `require` each other).
const BUNDLED: &[&str] = &[
    "shared/codec",
    "shared/wire",
    "renderer/emitter",
    "renderer/ipc_renderer",
    "renderer/context_bridge",
    "renderer/preload_require",
    "renderer/app_region",
    "renderer/runtime",
];

fn source_of(id: &str) -> &'static str {
    let path = format!("{id}.js");
    JS_SOURCES
        .iter()
        .find(|(p, _)| *p == path)
        .map(|(_, s)| *s)
        .unwrap_or_else(|| panic!("embedded JS source {path}"))
}

fn arch() -> &'static str {
    match std::env::consts::ARCH {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        "x86" => "ia32",
        other => other,
    }
}

/// The renderer runtime for one page, as a script that does nothing outside a top-level frame.
pub fn renderer_user_script(cfg: &RendererConfig) -> String {
    let config = serde_json::json!({
        "nonce": cfg.nonce,
        "webContentsId": cfg.web_contents_id,
        "platform": cfg.platform,
        "frameless": cfg.frameless,
        "arch": arch(),
        "preloadPath": cfg.preload.as_ref().map(|(p, _)| p.to_string_lossy().into_owned()),
        "versions": {
            "electron": crate::ELECTRON_VERSION,
            "rustron": env!("CARGO_PKG_VERSION"),
        },
    });
    let mut out = String::new();
    out.push_str("(function () {\n'use strict';\nif (window.top !== window) return;\n");
    // The engine's structured clone, handed over by the runtime's setup for this script only.
    out.push_str(
        "var cloneNative = globalThis.__karuiCloneNative || null;\n\
         delete globalThis.__karuiCloneNative;\n",
    );
    out.push_str("var defs = {\n");
    for id in BUNDLED {
        out.push_str(&format!(
            "{id:?}: function (exports, module, require) {{\n{}\n}},\n",
            source_of(id)
        ));
    }
    out.push_str("};\nvar cache = {};\n");
    out.push_str(
        "function req(id) {\n  if (cache[id]) return cache[id].exports;\n  \
         var m = { exports: {} };\n  cache[id] = m;\n  defs[id].call(m.exports, m.exports, m, req);\n  \
         return m.exports;\n}\n",
    );
    // The preload runs as a function body, so a syntax error in it is the only thing that can
    // stop this script from loading.
    match &cfg.preload {
        Some((_, source)) => out.push_str(&format!(
            "var preload = function (exports, require, module, process, __filename, __dirname) {{\n{source}\n}};\n"
        )),
        None => out.push_str("var preload = null;\n"),
    }
    out.push_str(&format!(
        "req('renderer/runtime').start({config}, preload, cloneNative);\n"
    ));
    out.push_str("})();\n");
    out
}

/// The text of an IPC message in a console line from the page with `nonce`; `None` for any other
/// console line (including one that tries the prefix with the wrong nonce).
pub fn transport_text<'a>(message: &'a str, nonce: &str) -> Option<&'a str> {
    let rest = message.strip_prefix("\u{1}rustron:")?;
    let rest = rest.strip_prefix(nonce)?;
    rest.strip_prefix(':')
}

/// The script that hands `text` (codec text) to the page's runtime.
pub fn deliver_script(nonce: &str, text: &str) -> String {
    format!(
        "window.__rustronDeliver({}, {});",
        serde_json::Value::from(nonce),
        serde_json::Value::from(text)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transport_text_checks_the_nonce() {
        assert_eq!(transport_text("\u{1}rustron:abc:{}", "abc"), Some("{}"));
        assert_eq!(transport_text("\u{1}rustron:abd:{}", "abc"), None);
        assert_eq!(transport_text("hello", "abc"), None);
    }
}
