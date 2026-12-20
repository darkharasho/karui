//! Runs every `tests/js/<area>/*.{js,mjs,cjs}` file under `karui-node` and checks it against the
//! sibling `<name>.out` file (exact stdout) and the file's header comments:
//!
//! - `// exit: N` sets the expected exit code (default 0);
//! - `// stderr-contains: <text>` requires `<text>` in stderr (may repeat);
//! - `// rustron-only` (or `// rustron-only: <reason>`) skips the Node comparison (for tests of internals).
//!
//! Headers are the leading `//` comment lines of the file. Unless a file is `rustron-only`, the same
//! checks also run against `node` when it is Node v24.22.3, so the `.out` files stay Node's output.
//! Without that Node the comparison is skipped with a note, unless `KARUI_REQUIRE_NODE=1` (set in
//! CI), which makes it a failure.
//!
//! Files whose name starts with `_` are helpers for the tests next to them, not tests.
//!
//! Every run gets `RUSTRON_TEST_HTTP`, the base URL of the local HTTP server of
//! `support/http_fixture.rs`, started once per test binary.
//!
//! One `#[test]` per area directory: `cargo test -p karui-js --test js_suite <area>`.

#[path = "support/http_fixture.rs"]
mod http_fixture;

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

const RUSTRON_NODE: &str = env!("CARGO_BIN_EXE_karui-node");
/// `karui-node` with the test extension and Electron's error policy: runs the `extension` area.
const RUSTRON_EXT_TEST: &str = env!("CARGO_BIN_EXE_karui-ext-test");
/// How long one test file may run.
const TIMEOUT: Duration = Duration::from_secs(30);

/// The Node version whose behaviour is the reference.
const NODE_VERSION: &str = "v24.22.3";

macro_rules! js_areas {
    ($($name:ident $(=> $dir:literal)?),* $(,)?) => {
        $(
            #[test]
            fn $name() {
                run_area(js_areas!(@dir $name $($dir)?));
            }
        )*
    };
    (@dir $name:ident) => { stringify!($name) };
    (@dir $name:ident $dir:literal) => { $dir };
}

js_areas! {
    basic,
    fs,
    loop_ => "loop",
    modules,
    globals,
    std,
    sys,
    child_process,
    stream,
    fetch,
    net,
    extension,
}

#[derive(Debug, Default)]
struct Headers {
    exit: i32,
    stderr_contains: Vec<String>,
    rustron_only: bool,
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
        } else if let Some(text) = comment.strip_prefix("stderr-contains:") {
            headers.stderr_contains.push(text.trim().to_owned());
        } else if comment == "rustron-only" || comment.starts_with("rustron-only:") {
            headers.rustron_only = true;
        }
    }
    headers
}

fn area_files(area: &str) -> Vec<PathBuf> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/js")
        .join(area);
    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("reading {}: {e}", dir.display()))
        .map(|entry| entry.unwrap().path())
        .filter(|p| {
            p.is_file()
                && !p
                    .file_name()
                    .is_some_and(|n| n.to_string_lossy().starts_with('_'))
                && matches!(
                    p.extension().and_then(|e| e.to_str()),
                    Some("js" | "mjs" | "cjs")
                )
        })
        .collect();
    files.sort();
    assert!(!files.is_empty(), "no tests in {}", dir.display());
    files
}

/// `Some(path)` when `node` on PATH is the reference version. Otherwise `None`, or a panic when
/// `KARUI_REQUIRE_NODE=1`.
fn reference_node() -> Option<&'static str> {
    static NODE: OnceLock<Result<&'static str, String>> = OnceLock::new();
    let required = std::env::var_os("KARUI_REQUIRE_NODE").is_some_and(|v| v == "1");
    let node = NODE.get_or_init(|| {
        let why = match Command::new("node").arg("--version").output() {
            Ok(out) => {
                let version = String::from_utf8_lossy(&out.stdout).trim().to_owned();
                if version == NODE_VERSION {
                    return Ok("node");
                }
                format!("node is {version:?}, not {NODE_VERSION}")
            }
            Err(e) => format!("cannot run node: {e}"),
        };
        if !required {
            eprintln!("note: {why}; skipping the Node comparison");
        }
        Err(why)
    });
    match node {
        Ok(node) => Some(node),
        Err(why) if required => {
            panic!("{why}, and KARUI_REQUIRE_NODE=1 requires the Node comparison")
        }
        Err(_) => None,
    }
}

fn http_fixture_url() -> &'static str {
    static URL: OnceLock<String> = OnceLock::new();
    URL.get_or_init(http_fixture::start)
}

/// Runs `program file`. A run that outlives `TIMEOUT` (an event loop that never empties) is
/// killed and returns `None`.
fn run(program: &str, file: &Path) -> Option<Output> {
    let mut child = Command::new(program)
        .arg(file)
        .current_dir(file.parent().unwrap())
        .env("RUSTRON_TEST_HTTP", http_fixture_url())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap_or_else(|e| panic!("running {program}: {e}"));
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
    Some(Output {
        status: status?,
        stdout,
        stderr,
    })
}

fn check(
    program: &str,
    file: &Path,
    headers: &Headers,
    expected: &str,
    failures: &mut Vec<String>,
) {
    let name = format!("{} under {program}", file.display());
    let Some(out) = run(program, file) else {
        failures.push(format!("{name}: still running after {TIMEOUT:?}, killed"));
        return;
    };
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    let mut problems = Vec::new();
    if stdout != expected {
        problems.push(format!(
            "stdout differs\n--- expected\n{expected}--- actual\n{stdout}---"
        ));
    }
    if out.status.code() != Some(headers.exit) {
        problems.push(format!(
            "exit code {:?}, expected {}",
            out.status.code(),
            headers.exit
        ));
    }
    for text in &headers.stderr_contains {
        if !stderr.contains(text.as_str()) {
            problems.push(format!("stderr lacks {text:?}"));
        }
    }
    if !problems.is_empty() {
        failures.push(format!(
            "{name}:\n{}\n--- stderr\n{stderr}---",
            problems.join("\n")
        ));
    }
}

fn run_area(area: &str) {
    let mut failures = Vec::new();
    for file in area_files(area) {
        let source = std::fs::read_to_string(&file).unwrap();
        let headers = parse_headers(&source);
        let out_file = file.with_extension("out");
        let expected = std::fs::read_to_string(&out_file)
            .unwrap_or_else(|e| panic!("reading {}: {e}", out_file.display()))
            .replace("\r\n", "\n");
        let program = if area == "extension" {
            RUSTRON_EXT_TEST
        } else {
            RUSTRON_NODE
        };
        check(program, &file, &headers, &expected, &mut failures);
        if !headers.rustron_only {
            if let Some(node) = reference_node() {
                check(node, &file, &headers, &expected, &mut failures);
            }
        }
    }
    assert!(
        failures.is_empty(),
        "{} failure(s):\n\n{}",
        failures.len(),
        failures.join("\n\n")
    );
}
