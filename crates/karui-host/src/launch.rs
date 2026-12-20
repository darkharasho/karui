//! Starting GPUI, and what happens when there is no GPU.

use std::path::PathBuf;
use std::sync::mpsc;

use gpui::{App, AppContext as _, Context, IntoElement, Render, Window, WindowOptions, div, px, size};
use gpui::{Bounds, QuitMode, WindowBounds};
use karui_js::{MainEntry, Runtime, RuntimeOptions};

/// Exit code when no usable GPU was found.
pub const EXIT_NO_GPU: i32 = 3;

/// What the user sees when the GPU can't start.
pub fn gpu_error_message(detail: &str) -> String {
    format!(
        "KarUI needs a working GPU (Vulkan on Linux, Direct3D 11 on Windows) and couldn't start one: {detail}"
    )
}

/// Prints the GPU message to stderr, shows it in a message box on Windows (GUI apps have no
/// console), and exits with `EXIT_NO_GPU`.
fn exit_no_gpu(detail: &str) -> ! {
    let message = gpu_error_message(detail);
    eprintln!("{message}");
    #[cfg(windows)]
    show_message_box(&message);
    std::process::exit(EXIT_NO_GPU)
}

#[cfg(windows)]
fn show_message_box(message: &str) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};
    let wide = |s: &str| s.encode_utf16().chain(std::iter::once(0)).collect::<Vec<u16>>();
    let (text, title) = (wide(message), wide("KarUI"));
    // SAFETY: both buffers are NUL-terminated and outlive the call.
    unsafe {
        MessageBoxW(std::ptr::null_mut(), text.as_ptr(), title.as_ptr(), MB_OK | MB_ICONERROR);
    }
}

/// Windows: a Direct3D 11 failure panics inside `Application::run`. Turn that one panic into
/// the GPU message and exit code; other panics go to the previous hook.
fn install_gpu_panic_hook() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let payload = info.payload();
        let text = payload
            .downcast_ref::<String>()
            .map(String::as_str)
            .or_else(|| payload.downcast_ref::<&str>().copied());
        match text {
            Some(text) if text.contains("failed to initialize graphics") => exit_no_gpu(text),
            _ => previous(info),
        }
    }));
}

struct Blank;

impl Render for Blank {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

/// `karui --smoke`: JS evaluates `1 + 1` on the `main-js` thread, a 400x300 window draws its
/// first frame, and the result is printed. Returns the process exit code.
pub fn smoke() -> anyhow::Result<i32> {
    let (js_tx, js_rx) = mpsc::channel::<anyhow::Result<i32>>();
    std::thread::Builder::new()
        .name("main-js".into())
        .spawn(move || {
            let result = (|| {
                let options = RuntimeOptions {
                    argv: Vec::new(),
                    exec_path: std::env::current_exe()?,
                    cwd: std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")),
                    errors: Default::default(),
                };
                let mut runtime = Runtime::new(options)?;
                // The runtime reports a script's value as its exit code.
                runtime.run_main(MainEntry::Eval("process.exitCode = 1 + 1".into()))
            })();
            let _ = js_tx.send(result);
        })?;
    let js = js_rx.recv()??;

    install_gpu_panic_hook();
    gpui_platform::application()
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(move |cx: &mut App| {
            let bounds = Bounds::centered(None, size(px(400.), px(300.)), cx);
            let opening = cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    ..Default::default()
                },
                move |window, cx| {
                    window.on_next_frame(move |_, cx| {
                        println!("smoke: js={js} frame=ok");
                        cx.quit();
                    });
                    cx.new(|_| Blank)
                },
            );
            cx.spawn(async move |_| {
                if let Err(e) = opening.await {
                    exit_no_gpu(&format!("{e:#}"));
                }
            })
            .detach();
        });
    Ok(0)
}
