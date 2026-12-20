//! Runs every `tests/electron/<area>/<name>.js` under `karui-electron-test` (the fake UI) and
//! checks stdout against `<name>.out` and the header comments:
//!
//! - `// exit: N` the expected exit code (default 0);
//! - `// app-dir: <dir>` runs the app in that directory (next to the case) instead of the file,
//!   as `electron <dir>` does;
//! - `// stderr-contains: <text>` requires `<text>` in stderr (may repeat);
//! - `// env: KEY=VALUE` sets an environment variable for the run (may repeat);
//! - `// rustron-only: <reason>` the case has no Electron reference output (its `.out` is written
//!   by hand); `tools/electron-ref` skips it.
//!
//! - `// host-only: <reason>` the case needs the real host (a page, a CSS rewrite); this suite
//!   skips it and `crates/rustron-host/tests/e2e.rs` runs it.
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
    stubs,
    dialog,
    instance,
    preload,
}

#[derive(Debug, Default)]
struct Headers {
    exit: i32,
    stderr_contains: Vec<String>,
    app_dir: Option<String>,
    env: Vec<(String, String)>,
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

fn run(file: &Path, headers: &Headers) -> Option<Run> {
    let target = match &headers.app_dir {
        Some(dir) => file.parent().unwrap().join(dir),
        None => file.to_path_buf(),
    };
    let mut child = Command::new(RUNNER)
        .arg(target)
        .current_dir(file.parent().unwrap())
        .envs(headers.env.iter().map(|(k, v)| (k, v)))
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
    let mut failures = Vec::new();
    for file in area_files(area) {
        let source = std::fs::read_to_string(&file).unwrap();
        if source.lines().any(|l| l.trim().starts_with("// host-only:")) {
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
