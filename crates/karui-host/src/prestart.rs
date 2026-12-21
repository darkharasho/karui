//! Starting a page's renderer before the UI thread handles the load.
//!
//! The UI thread spends its first ~200 ms creating the window and the GPU device while the main
//! process (on its own thread) has already asked for the page. [`Prestarter`] watches the command
//! stream on its way to the UI thread and starts the renderer for a `LoadUrl` at once, on the
//! forwarder thread. `HostCore::load_url` then adopts the [`PreparedPage`] instead of spawning.
//! The UI thread only ever takes the map lock briefly; file reads and the spawn happen outside it.

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex};

use karui_electron::{renderer_user_script, RendererConfig, UiCommand, UiEvent};
use karui_renderer::{
    page_scripts_from_html, spawn, RendererBoot, RendererHandle, RendererOutput,
};
use karui_tree::StyleTable;
use serde_json::Value;
use tokio::sync::mpsc::UnboundedSender;

use crate::commands::{Deliver, file_url_path, nonce, platform, read_preload, retire};

/// A page whose renderer is running but which no window has adopted yet.
pub struct PreparedPage {
    pub url: String,
    pub renderer: Option<RendererHandle>,
    pub styles: StyleTable,
    /// Renderer outputs that arrived before the page was adopted, replayed in order on adoption.
    pub early: Vec<RendererOutput>,
    /// `karui-styles.json` was there but did not parse (the caller counts it as an error).
    pub styles_failed: bool,
}

impl Drop for PreparedPage {
    /// A prestart nobody adopted retires its renderer, so `join_retired` still sees the thread.
    fn drop(&mut self) {
        if let Some(handle) = self.renderer.take() {
            retire(handle);
        }
    }
}

#[derive(Debug)]
pub enum PageError {
    /// Not a `file://` URL.
    NotAFile,
    Read(String),
    Scripts(String),
}

/// Reads `url`'s page, starts its renderer and loads its style table. `preload` is the preload
/// script's path. The caller reports (and counts) errors.
pub fn prepare_page(
    wc: u32,
    url: &str,
    preload: Option<&str>,
    viewport: (f32, f32),
    ipc_tap: UnboundedSender<UiEvent>,
    deliver: Deliver,
) -> Result<PreparedPage, PageError> {
    let path = file_url_path(url).ok_or(PageError::NotAFile)?;
    let html = std::fs::read_to_string(&path)
        .map_err(|err| PageError::Read(format!("{}: {err}", path.display())))?;
    let base = path.parent().unwrap_or(Path::new("."));
    let (page_scripts, title) = page_scripts_from_html(&html, base)
        .map_err(|err| PageError::Scripts(format!("{}: {err:#}", path.display())))?;
    let preload = preload.and_then(read_preload);
    let nonce = nonce();
    let boot = RendererBoot {
        web_contents_id: wc,
        user_script: renderer_user_script(&RendererConfig {
            nonce: nonce.clone(),
            web_contents_id: wc,
            preload,
            platform: platform(),
            frameless: true,
        }),
        nonce,
        page_scripts,
        title,
        viewport,
        platform: platform(),
    };
    let styles_path = base.join("karui-styles.json");
    let mut styles_failed = false;
    let styles = match std::fs::read_to_string(&styles_path) {
        Ok(json) => StyleTable::from_json(&json).unwrap_or_else(|err| {
            eprintln!("karui: {}: {err}", styles_path.display());
            styles_failed = true;
            crate::commands::empty_styles()
        }),
        Err(err) => {
            eprintln!("karui: no karui-styles.json next to {}: {err}", path.display());
            crate::commands::empty_styles()
        }
    };
    // Styles are read first: the renderer starts last, so the page is in the map soon after.
    let renderer = spawn(boot, ipc_tap, Box::new(move |out| deliver(wc, out)));
    Ok(PreparedPage {
        url: url.to_owned(),
        renderer: Some(renderer),
        styles,
        early: Vec::new(),
        styles_failed,
    })
}

/// Prestarted pages by web contents id. The UI thread and the forwarder share it.
pub type Prestarted = Arc<Mutex<HashMap<u32, PreparedPage>>>;

/// What the forwarder needs to prestart pages (from `HostCore::enable_prestart`).
pub struct PrestartParts {
    pub ipc_tap: UnboundedSender<UiEvent>,
    pub deliver: Deliver,
    pub map: Prestarted,
}

/// Watches commands on their way to the UI thread and starts renderers early.
pub struct Prestarter {
    parts: PrestartParts,
    /// `wc` -> (preload path, window width and height) from `CreateWindow`.
    windows: HashMap<u32, (Option<String>, (f32, f32))>,
}

impl Prestarter {
    pub fn new(parts: PrestartParts) -> Prestarter {
        Prestarter { parts, windows: HashMap::new() }
    }

    pub fn observe(&mut self, cmd: &UiCommand) {
        match cmd {
            UiCommand::CreateWindow { web_contents_id, options, preload, .. } => {
                let number = |key: &str, default: f32| {
                    options.get(key).and_then(Value::as_i64).map_or(default, |v| v as f32)
                };
                self.windows.insert(
                    *web_contents_id,
                    (preload.clone(), (number("width", 800.0), number("height", 600.0))),
                );
            }
            UiCommand::LoadUrl { web_contents_id: wc, url } => {
                let Some((preload, viewport)) = self.windows.get(wc) else { return };
                if !url.starts_with("file://") {
                    return;
                }
                // No lock is held while the page is read and its renderer spawned.
                let Ok(page) = prepare_page(
                    *wc,
                    url,
                    preload.as_deref(),
                    *viewport,
                    self.parts.ipc_tap.clone(),
                    Arc::clone(&self.parts.deliver),
                ) else {
                    return;
                };
                if std::env::var_os("KARUI_TRACE").is_some() {
                    eprintln!("prestart: wc={wc} {url}");
                }
                let replaced = self.parts.map.lock().unwrap().insert(*wc, page);
                drop(replaced);
            }
            _ => {}
        }
    }
}
