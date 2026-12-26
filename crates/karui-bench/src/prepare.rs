//! Builds a throwaway copy of the stage dir for each run, with the probe injected for Electron.
use anyhow::{Context, Result};
use std::path::Path;

/// Adds `<script src="{src}"></script>` immediately before the first `<script` tag,
/// else before `</head>`, else at the start.
pub fn inject_script(html: &str, src: &str) -> String {
    let tag = format!("<script src=\"{src}\"></script>");
    let at = html.find("<script").or_else(|| html.find("</head>")).unwrap_or(0);
    format!("{}{}{}", &html[..at], tag, &html[at..])
}

/// Adds the probe tag after the last `</script>` (or falls back to `inject_script`).
fn inject_after_last_script(html: &str, src: &str) -> String {
    match html.rfind("</script>") {
        Some(i) => {
            let at = i + "</script>".len();
            format!("{}<script src=\"{src}\"></script>{}", &html[..at], &html[at..])
        }
        None => inject_script(html, src),
    }
}

/// Rewrites the CSP meta so the probe's report POST to the bench's loopback server is allowed.
/// Html without a CSP meta is returned unchanged.
pub fn relax_csp(html: &str) -> String {
    let Some(meta_at) = html.find("Content-Security-Policy") else {
        return html.to_string();
    };
    let Some(c_rel) = html[meta_at..].find("content=\"") else {
        eprintln!("warning: CSP meta found but its content attribute is not double-quoted; leaving it unrewritten");
        return html.to_string();
    };
    let start = meta_at + c_rel + "content=\"".len();
    let Some(len) = html[start..].find('"') else {
        eprintln!("warning: CSP meta content attribute is unterminated; leaving it unrewritten");
        return html.to_string();
    };
    let mut csp = html[start..start + len].to_string();
    if let Some(i) = csp.find("connect-src") {
        let end = csp[i..].find(';').map_or(csp.len(), |e| i + e);
        csp.insert_str(end, " http://127.0.0.1:*");
    } else {
        csp = format!("{}; connect-src 'self' http://127.0.0.1:*", csp.trim_end().trim_end_matches(';'));
    }
    format!("{}{}{}", &html[..start], csp, &html[start + len..])
}

/// Copies a directory tree. Symlinks are recreated, not followed (the stage's `node_modules` is a
/// link into HML's checkout, which must neither be copied nor written).
pub fn copy_dir(from: &Path, to: &Path) -> Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let dest = to.join(entry.file_name());
        let kind = entry.file_type()?;
        if kind.is_symlink() {
            copy_link(&entry.path(), &dest)?;
        } else if kind.is_dir() {
            copy_dir(&entry.path(), &dest)?;
        } else {
            std::fs::copy(entry.path(), &dest)?;
        }
    }
    Ok(())
}

#[cfg(unix)]
fn copy_link(from: &Path, to: &Path) -> Result<()> {
    std::os::unix::fs::symlink(std::fs::read_link(from)?, to)?;
    Ok(())
}

#[cfg(windows)]
fn copy_link(from: &Path, to: &Path) -> Result<()> {
    let target = std::fs::read_link(from)?;
    if std::fs::metadata(from)?.is_dir() {
        std::os::windows::fs::symlink_dir(&target, to)?;
    } else {
        std::os::windows::fs::symlink_file(&target, to)?;
    }
    Ok(())
}

/// What the Electron probe is told. HML's main uses `loadFile`, so there is no query string; the
/// config is written into the probe file itself.
pub struct ProbeConfig<'a> {
    pub t0_ms: u128,
    pub report_url: &'a str,
    /// The scripted scroll and typing after the first screen; `None` reports the first screen only.
    pub drive: Option<&'a crate::DriveSpec>,
}

/// The probe file's text: a config line, then the probe.
pub fn probe_with_config(probe_js: &str, config: &ProbeConfig) -> String {
    let drive = match config.drive {
        Some(spec) => format!("firstScreenOnly: false, drive: {}", serde_json::to_string(spec).expect("the spec serializes")),
        None => "firstScreenOnly: true".to_string(),
    };
    format!(
        "window.__KARUI_PROBE = {{ t0: {}, report: {}, {drive}, engine: \"electron\" }};\n{probe_js}",
        config.t0_ms,
        serde_json::to_string(config.report_url).expect("a string serializes"),
    )
}

/// Writes (or rewrites) the probe file in a stage copy made by [`prepare_electron_stage`]. The bench
/// rewrites it with the real `t0` just before launching, so the clock starts after the slow setup.
pub fn write_probe(stage: &Path, probe_js: &str, config: &ProbeConfig) -> Result<()> {
    let file = stage.join("out").join("renderer").join("__karui_probe.js");
    std::fs::write(&file, probe_with_config(probe_js, config)).with_context(|| format!("writing {}", file.display()))
}

/// Copies the stage dir to `dest` (a fresh copy for this run, so nothing the app writes leaks into
/// the next one), then injects the probe into the copy's `out/renderer/index.html` and relaxes
/// its CSP.
pub fn prepare_electron_stage(stage: &Path, dest: &Path, probe_js: &str, config: &ProbeConfig) -> Result<()> {
    copy_dir(stage, dest).with_context(|| format!("copying stage {}", stage.display()))?;
    write_probe(dest, probe_js, config)?;
    let renderer = dest.join("out").join("renderer");
    let index = renderer.join("index.html");
    let html = std::fs::read_to_string(&index).with_context(|| format!("reading {}", index.display()))?;
    std::fs::write(&index, inject_after_last_script(&relax_csp(&html), "./__karui_probe.js"))?;
    // The focus hook only serves the drive; a first-screen-only run keeps the app's own main.
    if config.drive.is_some() {
        install_focus_hook(dest)?;
    }
    Ok(())
}

/// What the probe logs (`console.log`) to ask the main process to focus its window.
pub const FOCUS_TOKEN: &str = "__karui_bench_focus__";
/// What the probe logs, followed by one character, to ask the main process to type that key.
pub const KEY_TOKEN: &str = "__karui_bench_key__:";

/// The stage's new main: on the probe's requests it shows and focuses the window that asked (in the
/// main process, where `BrowserWindow` lives), or presses one key in it through the page's own
/// debugger session (CDP, no port is opened), so a typing sample starts at a real keystroke as
/// KarUI's does. Then it loads the app's own main.
fn focus_hook(app_main: &str) -> String {
    format!(
        r#"// Added by karui-bench: focuses a window when its page logs {token}, and types a character
// into it when its page logs {key_token} followed by that character (the probe does both, around
// its scripted scroll and typing), then loads the app's own main.
const {{ app }} = require("electron");
async function pressKey(contents, char) {{
  if (!contents.debugger.isAttached()) contents.debugger.attach("1.3");
  const upper = char.toUpperCase();
  const code = char === " " ? "Space" : /[0-9]/.test(char) ? "Digit" + char : "Key" + upper;
  const key = {{ key: char, code, windowsVirtualKeyCode: upper.charCodeAt(0) }};
  await contents.debugger.sendCommand("Input.dispatchKeyEvent", {{ type: "keyDown", text: char, ...key }});
  await contents.debugger.sendCommand("Input.dispatchKeyEvent", {{ type: "keyUp", ...key }});
}}
app.on("browser-window-created", (_created, win) => {{
  win.webContents.on("console-message", (event, _level, legacyMessage) => {{
    const message = String(event && typeof event.message === "string" ? event.message : legacyMessage);
    if (win.isDestroyed()) return;
    if (message.startsWith({key_token:?})) {{
      pressKey(win.webContents, message.slice({key_token:?}.length))
        .catch((e) => console.error("karui-bench: key not sent: " + e));
    }} else if (message.includes({token:?})) {{
      win.show();
      win.focus();
    }}
  }});
}});
require({app_main:?});
"#,
        token = FOCUS_TOKEN,
        key_token = KEY_TOKEN,
    )
}

/// Points the stage copy's `package.json` main at [`focus_hook`] (written next to it).
fn install_focus_hook(dest: &Path) -> Result<()> {
    let pkg_path = dest.join("package.json");
    let mut pkg: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&pkg_path)?).context("reading the stage's package.json")?;
    let main = pkg.get("main").and_then(|m| m.as_str()).unwrap_or("index.js").to_string();
    let main = if main.starts_with("./") || main.starts_with("../") { main } else { format!("./{main}") };
    std::fs::write(dest.join("__karui_bench_main.js"), focus_hook(&main))?;
    pkg["main"] = serde_json::Value::String("./__karui_bench_main.js".into());
    std::fs::write(&pkg_path, serde_json::to_string_pretty(&pkg)?)?;
    Ok(())
}

/// A fresh copy of the stage dir for KarUI (it needs no probe: it reports from inside the host).
pub fn prepare_karui_stage(stage: &Path, dest: &Path) -> Result<()> {
    copy_dir(stage, dest).with_context(|| format!("copying stage {}", stage.display()))
}
