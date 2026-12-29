// No console window beside the app's on Windows.
#![cfg_attr(windows, windows_subsystem = "windows")]

use std::path::PathBuf;

use karui_host::headless::{self, HeadlessOptions};
use karui_host::bench::BenchOptions;
use karui_host::launch::{self, AppOptions};
use karui_host::packaged;

/// The most the SpiderMonkey nursery grows to, in MiB.
const NURSERY_MIB: u32 = 1;

const USAGE: &str = "usage: karui --smoke\n       karui --app-dir <dir> [app args…] [--no-renderer] [--bench-report <url> --bench-t0 <unix ms> [--bench-drive <spec.json>]]\n       karui --headless --app-dir <dir> [app args…] [--exit-after-first-screen] [--close-after-first-screen]";

fn main() {
    #[cfg(windows)]
    karui_host::console::use_parents();
    // The launcher asks whether this program can be loaded. Reaching this line is the answer.
    if std::env::args_os().skip(1).eq(["--probe"]) {
        // Not `println!`: a panic would read as a host that can't be loaded.
        let _ = std::io::Write::write_all(&mut std::io::stdout(), b"ok\n");
        return;
    }
    // This process may only be here to start the app again once another one has ended.
    karui_electron::relaunch::run_if_waiting();
    // Before any thread starts, so none of them gets an arena of its own beyond the cap.
    karui_host::idle::cap_malloc_arenas(karui_host::idle::ARENA_MAX);
    // SAFETY: no other thread exists yet, so nothing can read the environment while it is being
    // changed.
    let launcher = unsafe { packaged::take_launcher() };
    let command_line: Vec<String> = std::env::args().skip(1).collect();
    let (mut args, mut app_args) = launch::split_args(&command_line);
    // With no `--app-dir`, the app installed beside the executable, if any.
    let installed = if args.iter().any(|a| a == "--app-dir") {
        None
    } else {
        std::env::current_exe().ok().and_then(|exe| packaged::find(&exe, launcher))
    };
    if installed.is_some() {
        (args, app_args) = launch::split_packaged_args(&command_line);
    }
    let flag = |name: &str| args.iter().any(|a| a == name);
    #[cfg(target_os = "linux")]
    if let Some(found) = &installed {
        // SAFETY: as above.
        unsafe { karui_host::handoff::after_update(&found.app_dir, flag("--headless")) };
    }
    // After that wait: a launch that gives up there has not failed to start the app.
    if installed.is_some() {
        launch::begin_packaged(&command_line);
    }
    #[cfg(target_os = "linux")]
    if flag("--smoke") || (!flag("--headless") && (flag("--app-dir") || installed.is_some())) {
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
    let (app_dir, packaged_exec) = match installed {
        Some(found) => (Some(found.app_dir), Some(found.exec_path)),
        None => (value("--app-dir").map(PathBuf::from), None),
    };
    let result = if flag("--smoke") {
        karui_host::launch::smoke()
    } else if flag("--headless") {
        match app_dir {
            Some(app_dir) => headless::run(HeadlessOptions {
                app_dir,
                argv: app_args,
                packaged_exec,
                exit_after_first_screen: flag("--exit-after-first-screen"),
                close_after_first_screen: flag("--close-after-first-screen"),
            }),
            None => {
                eprintln!("{USAGE}");
                leave(2);
            }
        }
    } else if let Some(app_dir) = app_dir {
        let bench = match (value("--bench-report"), value("--bench-t0")) {
            (Some(report_url), Some(t0)) => match t0.parse() {
                Ok(t0_ms) => {
                    let drive = value("--bench-drive").map(|file| {
                        karui_host::bench_drive::DriveSpec::load(std::path::Path::new(&file)).unwrap_or_else(|e| {
                            eprintln!("karui: --bench-drive: {e:#}");
                            leave(2);
                        })
                    });
                    Some(BenchOptions { report_url, t0_ms, drive })
                }
                Err(_) => {
                    eprintln!("karui: --bench-t0 wants a number of milliseconds since the Unix epoch, got {t0:?}");
                    leave(2);
                }
            },
            (None, None) if value("--bench-drive").is_some() => {
                eprintln!("karui: --bench-drive needs --bench-report and --bench-t0");
                leave(2);
            }
            (None, None) => None,
            _ => {
                eprintln!("karui: --bench-report and --bench-t0 go together");
                leave(2);
            }
        };
        #[cfg(target_os = "linux")]
        if !karui_rescue::is_windowless(&command_line) {
            karui_electron::tell_when_refused(packaged::display_name(&app_dir));
        }
        launch::run(AppOptions { app_dir, argv: app_args, packaged_exec, no_renderer: flag("--no-renderer"), bench, ..Default::default() })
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
    karui_host::commands::join_retired(std::time::Duration::from_secs(3));
    // Same immediate exit (and flush) as the no-GPU exit: `std::process::exit` would run
    // SpiderMonkey's static destructors, on Windows as on Unix.
    launch::exit_now(code)
}
