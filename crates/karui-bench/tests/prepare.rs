use karui_bench::prepare::*;


#[test]
fn inject_before_first_script() {
    let out = inject_script("<head><script src=a.js></script></head>", "p.js");
    assert!(out.contains("<script src=\"p.js\"></script><script src=a.js>"), "{out}");
}

#[test]
fn inject_no_script_uses_head() {
    let out = inject_script("<head><title>x</title></head>", "p.js");
    assert_eq!(out, "<head><title>x</title><script src=\"p.js\"></script></head>");
}

#[test]
fn inject_bare_fragment_prepends() {
    assert_eq!(inject_script("<div></div>", "p.js"), "<script src=\"p.js\"></script><div></div>");
}

fn fake_stage() -> tempfile::TempDir {
    let st = tempfile::tempdir().unwrap();
    let renderer = st.path().join("out/renderer");
    std::fs::create_dir_all(renderer.join("assets")).unwrap();
    std::fs::write(
        renderer.join("index.html"),
        format!("<html><head><meta http-equiv=\"Content-Security-Policy\" content=\"{CSP}\"><script type=\"module\" src=\"./assets/a.js\"></script></head><body></body></html>"),
    )
    .unwrap();
    std::fs::write(renderer.join("assets/a.js"), "//app").unwrap();
    std::fs::write(st.path().join("package.json"), "{}").unwrap();
    st
}

#[test]
fn probe_config_carries_the_drive_spec() {
    let spec = karui_bench::DriveSpec::default();
    let config = ProbeConfig { t0_ms: 5, report_url: "http://127.0.0.1:1/r", drive: Some(&spec) };
    let probe = probe_with_config("// probe body", &config);
    assert!(probe.contains("firstScreenOnly: false"), "{probe}");
    assert!(probe.contains("\"scrollSteps\":60") && probe.contains("\"typeText\":\"valheim\""), "{probe}");
    assert!(probe.ends_with("// probe body"), "{probe}");
}

#[test]
fn probe_config_injected() {
    let st = fake_stage();
    let out = tempfile::tempdir().unwrap();
    let dest = out.path().join("stage");
    let config = ProbeConfig { t0_ms: 1766275200123, report_url: "http://127.0.0.1:4242/report", drive: None };
    prepare_electron_stage(st.path(), &dest, "// probe body", &config).unwrap();
    let html = std::fs::read_to_string(dest.join("out/renderer/index.html")).unwrap();
    assert!(html.find("__karui_probe.js").unwrap() > html.find("a.js").unwrap(), "{html}");
    let probe = std::fs::read_to_string(dest.join("out/renderer/__karui_probe.js")).unwrap();
    assert!(probe.contains("t0: 1766275200123"), "{probe}");
    assert!(probe.contains("\"http://127.0.0.1:4242/report\""), "{probe}");
    assert!(probe.contains("firstScreenOnly: true"), "{probe}");
    assert!(probe.ends_with("// probe body"), "{probe}");
    // the app's own files came along, and the stage it was copied from is untouched
    assert!(dest.join("out/renderer/assets/a.js").exists() && dest.join("package.json").exists());
    assert!(!std::fs::read_to_string(st.path().join("out/renderer/index.html")).unwrap().contains("__karui_probe"));
    assert!(!st.path().join("out/renderer/__karui_probe.js").exists());
}

#[test]
fn csp_relaxed() {
    let st = fake_stage();
    let out = tempfile::tempdir().unwrap();
    let dest = out.path().join("stage");
    prepare_electron_stage(st.path(), &dest, "", &ProbeConfig { t0_ms: 1, report_url: "http://127.0.0.1:1/r", drive: None }).unwrap();
    let html = std::fs::read_to_string(dest.join("out/renderer/index.html")).unwrap();
    assert!(html.contains("http://127.0.0.1:*"), "{html}");
    assert!(html.contains("img-src 'self' data: hml-art: https:"), "the rest of the CSP is unchanged: {html}");
}

#[cfg(unix)]
#[test]
fn stage_copy_keeps_symlinks_as_links() {
    let shared = tempfile::tempdir().unwrap();
    std::fs::write(shared.path().join("big.js"), "x").unwrap();
    let st = fake_stage();
    std::os::unix::fs::symlink(shared.path(), st.path().join("node_modules")).unwrap();
    let out = tempfile::tempdir().unwrap();
    prepare_karui_stage(st.path(), &out.path().join("s")).unwrap();
    let link = out.path().join("s/node_modules");
    assert_eq!(std::fs::read_link(&link).unwrap(), shared.path());
}

const CSP: &str = "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data: hml-art: https:";

#[test]
fn csp_without_connect_src_gets_one() {
    let html = format!("<meta http-equiv=\"Content-Security-Policy\"\n content=\"{CSP}\" />");
    let out = relax_csp(&html);
    let want = format!("{CSP}; connect-src 'self' http://127.0.0.1:*");
    assert!(out.contains(&format!("content=\"{want}\"")), "{out}");
}

#[test]
fn csp_existing_connect_src_is_extended() {
    let out = relax_csp("<meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'self'; connect-src 'self'; img-src 'self'\">");
    assert!(out.contains("connect-src 'self' http://127.0.0.1:*; img-src"), "{out}");
}

#[test]
fn no_csp_leaves_html_unchanged() {
    let html = "<html><head><script src=a.js></script></head></html>";
    assert_eq!(relax_csp(html), html);
}

/// Electron's window is focused (show() + focus(), in the main process) when the probe asks, just
/// before it drives: the stage's main becomes a small hook that then loads the app's own main.
#[test]
fn electron_main_focuses_the_window_when_the_probe_asks() {
    let st = fake_stage();
    std::fs::write(st.path().join("package.json"), r#"{"name":"hml","main":"./out/main/index.js"}"#).unwrap();
    let out = tempfile::tempdir().unwrap();
    let dest = out.path().join("stage");
    let spec = karui_bench::DriveSpec::default();
    prepare_electron_stage(st.path(), &dest, "", &ProbeConfig { t0_ms: 1, report_url: "http://127.0.0.1:1/r", drive: Some(&spec) }).unwrap();
    let pkg: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(dest.join("package.json")).unwrap()).unwrap();
    assert_eq!(pkg["name"], "hml");
    let main = pkg["main"].as_str().unwrap();
    let hook = std::fs::read_to_string(dest.join(main)).unwrap();
    assert!(hook.contains("require(\"./out/main/index.js\")"), "{hook}");
    assert!(hook.contains(".show()") && hook.contains(".focus()"), "{hook}");
    assert!(!hook.contains("backgroundThrottling"), "{hook}");
    assert!(hook.contains(FOCUS_TOKEN), "{hook}");
    let probe = include_str!("../../../bench/probe.js");
    assert!(probe.contains(FOCUS_TOKEN), "the probe asks with the same token");
    // The stage it was copied from keeps its own main.
    assert!(std::fs::read_to_string(st.path().join("package.json")).unwrap().contains("./out/main/index.js"));
}

/// Without a drive there is nothing to focus: the stage keeps the app's own main.
#[test]
fn no_focus_hook_without_a_drive() {
    let st = fake_stage();
    std::fs::write(st.path().join("package.json"), r#"{"name":"hml","main":"./out/main/index.js"}"#).unwrap();
    let out = tempfile::tempdir().unwrap();
    let dest = out.path().join("stage");
    prepare_electron_stage(st.path(), &dest, "", &ProbeConfig { t0_ms: 1, report_url: "http://127.0.0.1:1/r", drive: None }).unwrap();
    let pkg: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(dest.join("package.json")).unwrap()).unwrap();
    assert_eq!(pkg["main"], "./out/main/index.js");
    assert!(!dest.join("__karui_bench_main.js").exists());
}

/// Electron's typing sample starts at a real keystroke, as KarUI's does: the hook presses the key
/// through the page's own debugger session (CDP), with no debugging port opened.
#[test]
fn focus_hook_dispatches_cdp_key_events() {
    let st = fake_stage();
    let out = tempfile::tempdir().unwrap();
    let dest = out.path().join("stage");
    let spec = karui_bench::DriveSpec::default();
    prepare_electron_stage(st.path(), &dest, "", &ProbeConfig { t0_ms: 1, report_url: "http://127.0.0.1:1/r", drive: Some(&spec) }).unwrap();
    let hook = std::fs::read_to_string(dest.join("__karui_bench_main.js")).unwrap();
    for want in ["debugger.attach", "Input.dispatchKeyEvent", "\"keyDown\"", "\"keyUp\"", KEY_TOKEN] {
        assert!(hook.contains(want), "{want} in {hook}");
    }
    assert!(!hook.contains("remote-debugging-port") && !hook.contains("9333"), "{hook}");
}

#[test]
fn probe_types_with_real_keys() {
    let probe = include_str!("../../../bench/probe.js");
    assert!(probe.contains(KEY_TOKEN), "the probe asks with the same token");
    assert!(probe.contains("timeStamp"), "a sample starts at the keydown's timeStamp");
    assert!(!probe.contains("new Event('input'"), "no synthetic input events");
}

/// An idle Chromium answers a keystroke with an immediate catch-up frame stamped with the vsync
/// before the key, so "the frame drawing the value, then the next" ended at the next vsync, often
/// under one frame after the key (A0: 34 of 42 samples under 16.7 ms). The probe keeps a
/// `requestAnimationFrame` loop running for the whole typing phase (from two frames before the
/// first key), so the sample spans two frames of the running clock, as KarUI's drive does with
/// its own frame loop (karui-host `bench_drive::KeepFrames`).
#[test]
fn probe_keeps_frames_running_while_typing() {
    // A Windows checkout (core.autocrlf) gives probe.js CRLF line endings; the body search
    // below looks for "\n  }\n".
    let probe = include_str!("../../../bench/probe.js").replace("\r\n", "\n");
    let start = probe.find("async function type(").expect("the probe has type()");
    let body = &probe[start..];
    let body = &body[..body.find("\n  }\n").expect("type() ends")];
    assert!(body.contains("keepFrames()"), "type() starts the frame loop: {body}");
    assert!(body.contains("finally"), "type() stops the frame loop on every path: {body}");
    assert!(body.contains("await raf(); await raf(); await typeKeys"), "the first key lands on running frames: {body}");
    let keep = probe.find("function keepFrames(").expect("the probe has keepFrames()");
    let keep = &probe[keep..];
    let keep = &keep[..keep.find("\n  }\n").expect("keepFrames() ends")];
    assert!(keep.contains("requestAnimationFrame(tick)"), "the loop requests every frame: {keep}");
}
