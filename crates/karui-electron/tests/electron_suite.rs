//! Runs every `tests/electron/<area>/<name>.js` under `karui-electron-test` (the fake UI) and
//! checks stdout against `<name>.out` and the header comments:
//!
//! - `// exit: N` the expected exit code (default 0);
//! - `// app-dir: <dir>` runs the app in that directory (next to the case) instead of the file,
//!   as `electron <dir>` does;
//! - `// args: a b` passes those arguments after the app (split on spaces);
//! - `// stderr-contains: <text>` requires `<text>` in stderr (may repeat);
//! - `// env: KEY=VALUE` sets an environment variable for the run (may repeat); `{tmp}` in the
//!   value is a temp directory of the case's own, deleted after the run;
//! - `// karui-only: <reason>` the case has no Electron reference output (its `.out` is written
//!   by hand); `tools/electron-ref` skips it.
//! - `// linux-only: <reason>` the case needs Linux; elsewhere it is skipped.
//! - `// host-only: <reason>` the case needs the real host (a page, a CSS rewrite); this suite
//!   skips it.
//!
//! Files starting with `_` and the `.preload.js`/`.page.js` siblings are not cases. The `.out`
//! files are Electron 44.8.0's stdout (`tools/electron-ref`). One `#[test]` per area:
//! `cargo test -p karui-electron --test electron_suite <area>`.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const RUNNER: &str = env!("CARGO_BIN_EXE_karui-electron-test");
const TIMEOUT: Duration = Duration::from_secs(30);

macro_rules! areas {
    ($($name:ident),* $(,)?) => {
        $(
            #[test]
            fn $name() {
                run_area(stringify!($name));
            }
        )*
    };
}

areas! {
    pump,
    app,
    ipc,
    window,
    protocol,
    session,
    shell,
    image,
    safe_storage,
    dialog,
    instance,
    preload,
    notification,
    net,
}

#[derive(Debug, Default)]
struct Headers {
    exit: i32,
    stderr_contains: Vec<String>,
    app_dir: Option<String>,
    env: Vec<(String, String)>,
    args: Vec<String>,
}

fn parse_headers(source: &str) -> Headers {
    let mut headers = Headers::default();
    for line in source.lines() {
        let Some(comment) = line.trim().strip_prefix("//") else {
            break;
        };
        let comment = comment.trim();
        if let Some(code) = comment.strip_prefix("exit:") {
            headers.exit = code.trim().parse().expect("`// exit:` needs an integer");
        } else if let Some(dir) = comment.strip_prefix("app-dir:") {
            headers.app_dir = Some(dir.trim().to_owned());
        } else if let Some(args) = comment.strip_prefix("args:") {
            headers.args = args.split_whitespace().map(str::to_owned).collect();
        } else if let Some(pair) = comment.strip_prefix("env:") {
            let (key, value) = pair
                .trim()
                .split_once('=')
                .expect("`// env:` needs KEY=VALUE");
            headers.env.push((key.to_owned(), value.to_owned()));
        } else if let Some(text) = comment.strip_prefix("stderr-contains:") {
            headers.stderr_contains.push(text.trim().to_owned());
        }
    }
    headers
}

fn area_files(area: &str) -> Vec<PathBuf> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/electron")
        .join(area);
    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("reading {}: {e}", dir.display()))
        .map(|entry| entry.unwrap().path())
        .filter(|p| {
            let name = p.file_name().unwrap().to_string_lossy().into_owned();
            p.is_file()
                && name.ends_with(".js")
                && !name.starts_with('_')
                && !name.ends_with(".preload.js")
                && !name.ends_with(".page.js")
                && !name.ends_with(".child.js")
        })
        .collect();
    files.sort();
    assert!(!files.is_empty(), "no cases in {}", dir.display());
    files
}

struct Run {
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

/// What `{tmp}` stands for in a case's `// env:` values; removed when dropped.
struct TempDir(PathBuf);

impl TempDir {
    fn for_case(file: &Path) -> TempDir {
        let case = file.file_stem().unwrap().to_string_lossy();
        let dir = std::env::temp_dir().join(format!("karui-case-{case}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        TempDir(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn run(file: &Path, headers: &Headers) -> Option<Run> {
    let target = match &headers.app_dir {
        Some(dir) => file.parent().unwrap().join(dir),
        None => file.to_path_buf(),
    };
    let tmp = TempDir::for_case(file);
    let tmp_path = tmp.0.to_string_lossy().into_owned();
    let mut child = Command::new(RUNNER)
        .arg(target)
        .args(&headers.args)
        .current_dir(file.parent().unwrap())
        .envs(headers.env.iter().map(|(k, v)| (k, v.replace("{tmp}", &tmp_path))))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap_or_else(|e| panic!("running {RUNNER}: {e}"));
    let pipe = |mut r: Box<dyn Read + Send>| {
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            r.read_to_end(&mut buf).map(|_| buf).unwrap_or_default()
        })
    };
    let stdout = pipe(Box::new(child.stdout.take().unwrap()));
    let stderr = pipe(Box::new(child.stderr.take().unwrap()));
    let deadline = Instant::now() + TIMEOUT;
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break Some(status);
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    let (stdout, stderr) = (stdout.join().unwrap(), stderr.join().unwrap());
    Some(Run {
        code: status?.code(),
        stdout: String::from_utf8_lossy(&stdout).into_owned(),
        stderr: String::from_utf8_lossy(&stderr).into_owned(),
    })
}

fn run_area(area: &str) {
    run_files(area_files(area));
}

fn run_files(files: Vec<PathBuf>) {
    let mut failures = Vec::new();
    for file in files {
        let source = std::fs::read_to_string(&file).unwrap();
        if source.lines().any(|l| l.trim().starts_with("// host-only:")) {
            continue;
        }
        if !cfg!(target_os = "linux") && source.lines().any(|l| l.trim().starts_with("// linux-only:")) {
            println!("SKIPPED (linux-only): {}", file.display());
            continue;
        }
        let headers = parse_headers(&source);
        let out_file = file.with_extension("out");
        let expected = std::fs::read_to_string(&out_file)
            .unwrap_or_else(|e| panic!("reading {}: {e}", out_file.display()))
            .replace("\r\n", "\n");
        let name = file.display().to_string();
        let Some(run) = run(&file, &headers) else {
            failures.push(format!("{name}: still running after {TIMEOUT:?}, killed"));
            continue;
        };
        let mut problems = Vec::new();
        if run.stdout != expected {
            problems.push(format!(
                "stdout differs\n--- expected\n{expected}--- actual\n{}---",
                run.stdout
            ));
        }
        if run.code != Some(headers.exit) {
            problems.push(format!(
                "exit code {:?}, expected {}",
                run.code, headers.exit
            ));
        }
        for text in &headers.stderr_contains {
            if !run.stderr.contains(text.as_str()) {
                problems.push(format!("stderr lacks {text:?}"));
            }
        }
        if !problems.is_empty() {
            failures.push(format!(
                "{name}:\n{}\n--- stderr\n{}---",
                problems.join("\n"),
                run.stderr
            ));
        }
    }
    assert!(
        failures.is_empty(),
        "{} failure(s):\n\n{}",
        failures.len(),
        failures.join("\n\n")
    );
}

/// `webUtils.getPathForFile` hands back the `path` of the file objects a drop carries.
#[test]
fn get_path_for_file_returns_path() {
    let case = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/electron/preload/get-path-for-file.js");
    run_files(vec![case]);
}

/// `webContents.copy()` and friends reach the UI as `EditCommand`s for that window's web
/// contents, in order (the fake UI has no text fields, so this is checked on the command channel).
#[test]
fn webcontents_copy_routes_to_focused_window() {
    use karui_electron::{channel, run_script, AppSpec, EditCommand, UiCommand, UiEvent};
    const SCRIPT: &str = "const { app, BrowserWindow } = require('electron');\n\
        app.whenReady().then(() => {\n\
          const first = new BrowserWindow({ show: false });\n\
          const focused = new BrowserWindow({ show: false });\n\
          focused.webContents.selectAll();\n\
          focused.webContents.copy();\n\
          first.webContents.cut();\n\
          focused.webContents.paste();\n\
          app.exit(0);\n\
        });\n";
    let dir = std::env::temp_dir().join(format!("karui-edit-commands-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let script = dir.join("main.js");
    std::fs::write(&script, SCRIPT).unwrap();
    let spec = AppSpec {
        app_dir: dir.clone(),
        argv: Vec::new(),
        exec_path: PathBuf::from(RUNNER),
        cwd: dir.clone(),
        packaged: false,
    };
    let (port, handle) = channel(Box::new(|| {}));
    let main = std::thread::spawn(move || run_script(spec, script, port));
    let (mut contents, mut edits) = (Vec::new(), Vec::new());
    loop {
        match handle.commands.recv_timeout(TIMEOUT).expect("a command from the main process") {
            UiCommand::Start {} => handle.events.send(UiEvent::Ready {}).unwrap(),
            UiCommand::CreateWindow { web_contents_id, .. } => contents.push(web_contents_id),
            UiCommand::EditCommand { web_contents_id, command } => edits.push((web_contents_id, command)),
            UiCommand::Quit { .. } => break,
            _ => {}
        }
    }
    drop(handle);
    main.join().unwrap().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let [first, focused] = contents[..] else { panic!("two windows: {contents:?}") };
    assert_eq!(
        edits,
        [
            (focused, EditCommand::SelectAll),
            (focused, EditCommand::Copy),
            (first, EditCommand::Cut),
            (focused, EditCommand::Paste),
        ]
    );
}
