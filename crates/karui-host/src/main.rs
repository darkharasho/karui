use std::path::PathBuf;

use karui_host::headless::{self, HeadlessOptions};
use karui_host::bench::BenchOptions;
use karui_host::launch::{self, AppOptions};

/// The most the SpiderMonkey nursery grows to, in MiB.
const NURSERY_MIB: u32 = 1;

const USAGE: &str = "usage: karui --smoke\n       karui --app-dir <dir> [--no-renderer] [--bench-report <url> --bench-t0 <unix ms>]\n       karui --headless --app-dir <dir> [--exit-after-first-screen] [--close-after-first-screen]";

fn main() {
    // Before any thread starts, so none of them gets an arena of its own beyond the cap.
    karui_host::idle::cap_malloc_arenas(karui_host::idle::ARENA_MAX);
    let args: Vec<String> = std::env::args().skip(1).collect();
    let flag = |name: &str| args.iter().any(|a| a == name);
    #[cfg(target_os = "linux")]
    if flag("--smoke") || (!flag("--headless") && flag("--app-dir")) {
        // SAFETY: first thing in `main`: no other thread exists yet, so nothing can read the
        // environment while it is being changed.
        unsafe { karui_host::gpu_pin::apply_at_startup() };
    }
    // Both runtimes (main and renderer) start with a small nursery and no cached empty chunks.
    karui_js::set_default_gc_tuning(karui_js::GcTuning::low_memory(NURSERY_MIB));
    let value = |name: &str| {
        args.iter()
            .position(|a| a == name)
            .and_then(|i| args.get(i + 1))
            .cloned()
    };
    let result = if flag("--smoke") {
        karui_host::launch::smoke()
    } else if flag("--headless") {
        match value("--app-dir") {
            Some(dir) => headless::run(HeadlessOptions {
                app_dir: PathBuf::from(dir),
                exit_after_first_screen: flag("--exit-after-first-screen"),
                close_after_first_screen: flag("--close-after-first-screen"),
            }),
            None => {
                eprintln!("{USAGE}");
                leave(2);
            }
        }
    } else if let Some(dir) = value("--app-dir") {
        let bench = match (value("--bench-report"), value("--bench-t0")) {
            (Some(report_url), Some(t0)) => match t0.parse() {
                Ok(t0_ms) => Some(BenchOptions { report_url, t0_ms }),
                Err(_) => {
                    eprintln!("karui: --bench-t0 wants a number of milliseconds since the Unix epoch, got {t0:?}");
                    leave(2);
                }
            },
            (None, None) => None,
            _ => {
                eprintln!("karui: --bench-report and --bench-t0 go together");
                leave(2);
            }
        };
        launch::run(AppOptions { app_dir: PathBuf::from(dir), no_renderer: flag("--no-renderer"), bench })
    } else {
        eprintln!("{USAGE}");
        leave(2);
    };
    let code = match result {
        Ok(code) => code,
        Err(e) => {
            eprintln!("karui: {e:#}");
            1
        }
    };
    leave(code);
}

/// Ends the process without running exit handlers: SpiderMonkey's static destructors crash
/// (`MutexImpl::~MutexImpl`) while a runtime on another thread is still alive, and the main
/// process's runtime often is.
fn leave(code: i32) -> ! {
    use std::io::Write;
    karui_host::commands::join_retired(std::time::Duration::from_secs(3));
    let _ = std::io::stdout().flush();
    let _ = std::io::stderr().flush();
    #[cfg(unix)]
    unsafe {
        libc::_exit(code)
    }
    #[cfg(not(unix))]
    std::process::exit(code)
}
