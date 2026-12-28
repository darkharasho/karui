//! Starting GPUI, and what happens when there is no GPU.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, OnceLock, mpsc};
use std::time::{Duration, Instant};

use gpui::{
    AnyWindowHandle, App, AppContext as _, ClipboardItem, Context, Entity, Hsla, IntoElement, Render, Rgba,
    TitlebarOptions, Window, WindowDecorations, WindowOptions, div, px, size,
};
use gpui::{Bounds, QuitMode, WindowBounds};
use karui_electron::{EditCommand, UiEvent, WindowOp, channel, run_main_process};
use karui_js::{MainEntry, Runtime, RuntimeOptions};
use karui_renderer::RendererOutput;
use karui_rescue::{Marker, Reason};
use karui_tree::Cascade;
use serde_json::Value;

use crate::bench::{self, BenchOptions};
use crate::idle::QuietTimer;
use crate::commands::{ClipboardAnswer, ClipboardRequest, HostCore, NodeFocus, PageKey, WindowBackend, join_retired};
use crate::dialog::{self, DialogBackend, DialogRequest, GpuiPicker};
use crate::prestart::{PageError, PreparedPage, Prestarter};
use crate::view::WindowView;

/// Exit code when no usable GPU was found, or a packaged app can't start for another reason.
pub const EXIT_NO_GPU: i32 = karui_rescue::EXIT_CANT_START;

/// What the user sees when the GPU can't start.
pub fn gpu_error_message(detail: &str) -> String {
    format!(
        "KarUI needs a working GPU (Vulkan on Linux, Direct3D 11 on Windows) and couldn't start one: {detail}"
    )
}

/// Offers a packaged app's Electron version. Otherwise prints the GPU message to stderr, shows it in
/// a message box on Windows (GUI apps have no console), and exits with `EXIT_NO_GPU`.
fn exit_no_gpu(detail: &str) -> ! {
    #[cfg(target_os = "linux")]
    retry_unpinned();
    if let Some(packaged) = PACKAGED.get() {
        // The user is told, so this is not a launch that failed for no known reason.
        packaged.left_cleanly();
        // As in `retry_unpinned`.
        karui_electron::leave_data_folder();
        packaged.rescue(&Reason::NoGpu(detail.to_owned()));
    }
    let message = gpu_error_message(detail);
    karui_rescue::log(&message);
    #[cfg(windows)]
    show_message_box(&message);
    exit_now(EXIT_NO_GPU)
}

/// The packaged app this process runs, if it has a rescue program beside it.
static PACKAGED: OnceLock<PackagedLaunch> = OnceLock::new();

struct PackagedLaunch {
    app: karui_rescue::App,
    args: Vec<String>,
    /// `None` for a launch without a window, which says nothing about whether the app can start.
    marker: Option<Marker>,
}

/// How many launches in a row may fail before the user is asked.
const MAX_FAILED: u32 = 2;

/// Records a packaged launch, for the next ones to know whether it worked. If the last ones didn't,
/// offers the Electron version and does not return. Call it before any thread starts, and not before
/// an old app has the data folder no more. `args` is the whole command line.
pub fn begin_packaged(args: &[String]) {
    let Some(app) = karui_rescue::App::current() else { return };
    // On Linux a host that has the launcher's own name has none.
    if !app.rescue().is_file() || app.rescue() == app.host() || std::env::current_exe().is_ok_and(|exe| exe == app.rescue()) {
        return;
    }
    let is_windowless = karui_rescue::is_windowless(args);
    if karui_rescue::Turn::is_taken(&app.name()) {
        karui_rescue::dialog::report_busy(is_windowless);
        exit_now(EXIT_NO_GPU);
    }
    // Over ssh, say, no app could open a window.
    #[cfg(target_os = "linux")]
    let has_window = !is_windowless && karui_rescue::dialog::has_display();
    #[cfg(not(target_os = "linux"))]
    let has_window = !is_windowless;
    let (marker, failed) = has_window.then(|| Marker::begin(&app.name())).unzip();
    let packaged = PACKAGED.get_or_init(|| PackagedLaunch { app, args: args.to_vec(), marker });
    if failed.is_some_and(|failed| failed >= MAX_FAILED) && !packaged.is_running() {
        packaged.rescue(&Reason::KeepsFailing);
    }
}

impl PackagedLaunch {
    /// Whether the app runs already, on either engine. This launch then only hands its arguments over.
    fn is_running(&self) -> bool {
        karui_rescue::old_app::is_in_use(&karui_electron::default_user_data_dir(&self.app.folder()))
    }

    fn left_cleanly(&self) {
        if let Some(marker) = &self.marker {
            marker.left_cleanly();
        }
    }

    /// Has the rescue program tell the user about `reason`. Only returns if that can't be started.
    /// This process must be gone before Electron opens the data folder: on Linux it becomes the
    /// rescue program, on Windows that waits for its end.
    fn rescue(&self, reason: &Reason) {
        use std::io::Write;
        let mut command = std::process::Command::new(self.app.rescue());
        command.arg("--rescue").arg(reason.to_arg());
        #[cfg(windows)]
        command.args(["--after", &std::process::id().to_string()]);
        command.arg("--").args(&self.args);
        karui_js::scrub_gpu_pin(&mut command, &|name| std::env::var(name).ok());
        let _ = std::io::stdout().flush();
        let _ = std::io::stderr().flush();
        #[cfg(unix)]
        let error = std::os::unix::process::CommandExt::exec(&mut command);
        #[cfg(not(unix))]
        let error = match command.spawn() {
            Ok(_) => exit_now(EXIT_NO_GPU),
            Err(error) => error,
        };
        karui_rescue::log(format_args!("karui: {} can't be started: {error}", self.app.rescue().display()));
    }
}

/// Linux: when this launch pinned the Vulkan driver from a remembered adapter, the pin may be
/// stale (the GPU is gone or was swapped). Forget it and start over without it, once.
///
/// This replaces the process (`exec`) and does not spawn a child to wait for: HML takes a
/// single-instance lock before it opens its window, and a waiting parent would still hold it,
/// so the child would hand over its argv and quit. `exec` keeps the pid, closes the lock's
/// socket (Rust opens sockets close-on-exec), and the new image takes over the stale lock. It
/// also runs no static destructors. `KARUI_GPU_UNPINNED` stops a second retry, so a machine with
/// no GPU still ends in the message and exit code 3 (also when `exec` itself fails).
/// Note the retry can come after the main process's JS has run (the GPU is created after it
/// starts), so that JS runs twice, and a child it spawned meanwhile is orphaned.
#[cfg(target_os = "linux")]
fn retry_unpinned() {
    use std::io::Write;
    use std::os::unix::process::CommandExt;
    if std::env::var("KARUI_GPU_PINNED").as_deref() != Ok("1") {
        return;
    }
    if let Some(hint) = crate::gpu_pin::current_hint_path() {
        // Remember what failed, so the next launch doesn't pin from the same hint again.
        if let Ok(text) = std::fs::read_to_string(&hint) {
            let _ = std::fs::write(crate::gpu_pin::failed_path(&hint), text);
        }
        let _ = std::fs::remove_file(hint);
    }
    let Ok(exe) = std::env::current_exe() else { return };
    let _ = std::io::stdout().flush();
    let _ = std::io::stderr().flush();
    let mut command = std::process::Command::new(exe);
    if let Some(argv0) = std::env::args_os().next() {
        command.arg0(argv0);
    }
    crate::packaged::pass_launcher(&mut command);
    // Else an Electron waiting for an answer would take the end of its connection for a crash and
    // kill the new image, which has this pid.
    karui_electron::leave_data_folder();
    let err = command
        .args(std::env::args_os().skip(1))
        .env("KARUI_GPU_UNPINNED", "1")
        .env_remove("VK_LOADER_DRIVERS_SELECT")
        .env_remove("KARUI_GPU_PINNED")
        .exec();
    karui_rescue::log(format_args!("karui: couldn't restart without the GPU pin: {err}"));
}

/// Once `window` has presented its first frame, records that this launch works, and the Vulkan
/// driver it pinned, if any. Asked for once per process; later windows do nothing.
fn record_first_frame(window: &mut Window) {
    static ASKED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if ASKED.swap(true, std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    // Next-frame callbacks run before that frame is presented, so the second one is the first to
    // run after a present.
    window.on_next_frame(|window, _| {
        window.on_next_frame(|_, _| {
            if let Some(marker) = PACKAGED.get().and_then(|packaged| packaged.marker.as_ref()) {
                marker.drew();
            }
            #[cfg(target_os = "linux")]
            if std::env::var("KARUI_GPU_PINNED").as_deref() == Ok("1")
                && let Some(hint) = crate::gpu_pin::current_hint_path()
            {
                crate::gpu_pin::pinned_launch_drew(&hint);
            }
        });
    });
}

/// Ends the process at once, with no exit handlers and no CRT/DLL teardown. `std::process::exit`
/// runs SpiderMonkey's static destructors, which crash (`MutexImpl::~MutexImpl`) while the main
/// process's runtime (or a prestarted renderer's) is alive on another thread: exit 139, not 3.
/// Unix: `_exit` after flushing. Windows: `TerminateProcess` on ourselves, because `ExitProcess`
/// would still run the DLL detach teardown (the same static destructors).
/// Until now another instance could not have the data folder, so nothing may write there after.
pub fn exit_now(code: i32) -> ! {
    use std::io::Write;
    karui_electron::leave_data_folder();
    let _ = std::io::stdout().flush();
    let _ = std::io::stderr().flush();
    #[cfg(unix)]
    unsafe {
        libc::_exit(code)
    }
    #[cfg(windows)]
    unsafe {
        windows_sys::Win32::System::Threading::TerminateProcess(
            windows_sys::Win32::System::Threading::GetCurrentProcess(),
            code as u32,
        );
        // TerminateProcess on ourselves does not return; keep the type honest.
        std::process::abort()
    }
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

/// Splits karui's command line into its own flags and the app's arguments. A link (`nxm://…`, as
/// the registered protocol command passes it) ends karui's flags: whatever follows it is the app's,
/// so a crafted link can't add one.
pub fn split_args(args: &[String]) -> (Vec<String>, Vec<String>) {
    const FLAGS: [&str; 5] = [
        "--smoke",
        "--headless",
        "--no-renderer",
        "--exit-after-first-screen",
        "--close-after-first-screen",
    ];
    const VALUE_FLAGS: [&str; 4] = ["--app-dir", "--bench-report", "--bench-t0", "--bench-drive"];
    split(args, &FLAGS, &VALUE_FLAGS)
}

/// [`split_args`] for a packaged launch (`crate::packaged`): only `--headless` and its two
/// companions are karui's, and the app's arguments lose Chromium's switches.
pub fn split_packaged_args(args: &[String]) -> (Vec<String>, Vec<String>) {
    const FLAGS: [&str; 3] = ["--headless", "--exit-after-first-screen", "--close-after-first-screen"];
    let (own, app) = split(args, &FLAGS, &[]);
    (own, crate::packaged::app_args(&app))
}

fn split(args: &[String], flags: &[&str], value_flags: &[&str]) -> (Vec<String>, Vec<String>) {
    // A scheme of two letters or more, so that `C:\…` is not one.
    let is_link = |arg: &str| {
        arg.split_once(':').is_some_and(|(scheme, _)| {
            scheme.len() > 1
                && scheme.starts_with(|c: char| c.is_ascii_alphabetic())
                && scheme.chars().all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c))
        })
    };
    let (mut own, mut app) = (Vec::new(), Vec::new());
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        if flags.contains(&arg.as_str()) {
            own.push(arg.clone());
        } else if value_flags.contains(&arg.as_str()) {
            own.push(arg.clone());
            own.extend(rest.next().cloned());
        } else {
            app.push(arg.clone());
            if is_link(arg) {
                app.extend(rest.by_ref().cloned());
            }
        }
    }
    (own, app)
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

/// How long quitting waits for the main process and the renderer threads.
const SHUTDOWN: Duration = Duration::from_secs(3);

#[derive(Clone, Debug, Default)]
pub struct AppOptions {
    pub app_dir: PathBuf,
    /// The app's own arguments (a deep link, say): `process.argv` after the app directory.
    pub argv: Vec<String>,
    /// Set on a packaged launch (`crate::packaged`): what `process.execPath` is.
    pub packaged_exec: Option<PathBuf>,
    /// Run the main process and open windows, but never start a renderer runtime (the bench's
    /// renderer-cost baseline).
    pub no_renderer: bool,
    /// Tell the bench when the first screen was drawn.
    pub bench: Option<BenchOptions>,
    /// Where file dialogs are shown; `None` means [`GpuiPicker`].
    pub dialogs: Option<Arc<dyn DialogBackend>>,
}

/// What reaches the GPUI loop from other threads.
enum Msg {
    /// The main process queued a command.
    Wake,
    Output(PageKey, RendererOutput),
    /// A load thread finished (`HostCore::page_prepared`).
    PagePrepared(PageKey, Box<Result<PreparedPage, PageError>>),
    /// `run_main_process` returned.
    MainExited(i32),
}

/// What `HostCore` asked the windows to do. It is applied after `HostCore`'s borrow ends, so a
/// window that draws while opening can borrow the core again.
#[derive(Default)]
struct Effects {
    create: Vec<(u32, u32, Value)>,
    ops: Vec<(u32, WindowOp)>,
    titles: Vec<(u32, String)>,
    dirty: HashSet<u32>,
    /// What the batches applied this turn touched, by web contents (for the cached pieces).
    touched: HashMap<u32, (Vec<u64>, Cascade)>,
    /// By the page that asked: a reload installed in the same turn must not get these.
    focus: Vec<(PageKey, NodeFocus)>,
    edits: Vec<(u32, EditCommand)>,
    clipboard: Vec<(u32, u32, ClipboardRequest)>,
    dialogs: Vec<DialogRequest>,
    quit: Option<i32>,
}

impl WindowBackend for Effects {
    fn create(&mut self, id: u32, wc: u32, options: &Value) {
        self.create.push((id, wc, options.clone()));
    }
    fn op(&mut self, id: u32, op: WindowOp) {
        self.ops.push((id, op));
    }
    fn set_title(&mut self, id: u32, title: String) {
        self.titles.push((id, title));
    }
    fn batch_applied(&mut self, wc: u32, touched: &[u64], cascade: Cascade) {
        self.dirty.insert(wc);
        let entry = self.touched.entry(wc).or_default();
        entry.0.extend_from_slice(touched);
        entry.1.insert(cascade);
    }
    fn quit(&mut self, code: i32) {
        self.quit = Some(code);
    }
    fn node_focus(&mut self, page: PageKey, op: NodeFocus) {
        self.focus.push((page, op));
    }
    fn edit(&mut self, wc: u32, command: EditCommand) {
        self.edits.push((wc, command));
    }
    fn clipboard(&mut self, wc: u32, local_id: u32, request: ClipboardRequest) -> ClipboardAnswer {
        // GPUI's clipboard needs the app context, which this backend does not have: `drain` runs it.
        self.clipboard.push((wc, local_id, request));
        ClipboardAnswer::Later
    }
    fn dialog(&mut self, request: DialogRequest) -> Option<UiEvent> {
        // GPUI's pickers need the app context too: `drain` shows them and answers when they close.
        self.dialogs.push(request);
        None
    }
}

/// The GPUI side of one web contents.
struct Shown {
    window_id: u32,
    handle: AnyWindowHandle,
    view: Entity<WindowView>,
}

/// Everything the loop owns on the UI thread.
struct Ui {
    core: Rc<RefCell<HostCore>>,
    events: tokio::sync::mpsc::UnboundedSender<UiEvent>,
    commands: mpsc::Receiver<karui_electron::UiCommand>,
    /// By web contents id; filled when the window's first frame is built.
    shown: Rc<RefCell<HashMap<u32, Shown>>>,
    /// Windows closed before they finished opening.
    closed: Rc<RefCell<HashSet<u32>>>,
    /// Titles set on windows (by id) that are still opening.
    titles: Rc<RefCell<HashMap<u32, String>>>,
    /// What desktops match every window to the app by.
    app_id: String,
    /// Where file dialogs are shown.
    dialogs: Arc<dyn DialogBackend>,
    exit: Rc<Cell<Option<i32>>>,
    /// Waiting for the first screen; taken (and so reported once) when it arrives.
    bench: RefCell<Option<BenchOptions>>,
    /// A web contents that had its first screen of images before its window was shown.
    waiting: Cell<Option<u32>>,
    /// The loop's own inbox, so a window that has just opened can ask for another look.
    wake: async_channel::Sender<Msg>,
    /// Pages that drew lately; one that goes quiet gets a shrinking GC.
    quiet: RefCell<QuietTimer>,
    /// Whether a task is waiting for the next page to go quiet.
    quiet_task: Cell<bool>,
    /// The window operations the main process asked for, in order (tests).
    ops_seen: RefCell<Vec<(u32, WindowOp)>>,
}

fn hex_color(text: &str) -> Option<Hsla> {
    let hex = text.strip_prefix('#')?;
    let byte = |i: usize| u8::from_str_radix(hex.get(i..i + 2)?, 16).ok().map(|b| f32::from(b) / 255.0);
    let nibble = |i: usize| u8::from_str_radix(hex.get(i..i + 1)?, 16).ok().map(|b| f32::from(b * 17) / 255.0);
    let (r, g, b, a) = match hex.len() {
        3 => (nibble(0)?, nibble(1)?, nibble(2)?, 1.0),
        6 => (byte(0)?, byte(2)?, byte(4)?, 1.0),
        8 => (byte(0)?, byte(2)?, byte(4)?, byte(6)?),
        _ => return None,
    };
    Some(Rgba { r, g, b, a }.into())
}

/// `BrowserWindow` options -> GPUI window options. GPUI makes `app_id` the Wayland app id and both
/// parts of the X11 `WM_CLASS`.
fn window_options(options: &Value, app_id: &str, cx: &App) -> WindowOptions {
    let number = |key: &str| options.get(key).and_then(Value::as_f64).map(|v| v as f32);
    let flag = |key: &str| options.get(key).and_then(Value::as_bool);
    let content = size(px(number("width").unwrap_or(800.0)), px(number("height").unwrap_or(600.0)));
    let frameless = flag("frame") == Some(false)
        || matches!(options.get("titleBarStyle").and_then(Value::as_str), Some("hidden" | "hiddenInset"));
    let title = options.get("title").and_then(Value::as_str).map(|t| t.to_owned().into());
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, content, cx))),
        titlebar: Some(TitlebarOptions {
            title,
            appears_transparent: frameless,
            traffic_light_position: None,
        }),
        window_min_size: match (number("minWidth"), number("minHeight")) {
            (None, None) => None,
            (w, h) => Some(size(px(w.unwrap_or(0.0)), px(h.unwrap_or(0.0)))),
        },
        window_decorations: frameless.then_some(WindowDecorations::Client),
        app_id: Some(app_id.into()),
        ..Default::default()
    }
}

impl Ui {
    /// Shows a file dialog ([`AppOptions::dialogs`]); its answer goes to the main process when the user is done.
    fn show_dialog(&self, request: DialogRequest, cx: &mut App) {
        let events = self.events.clone();
        match request {
            DialogRequest::Open { request_id, options } => {
                let chosen = self.dialogs.open(options, cx);
                cx.spawn(async move |_| {
                    let chosen = chosen.await.unwrap_or(Ok(None));
                    let _ = events.send(dialog::open_result(request_id, chosen));
                })
                .detach();
            }
            DialogRequest::Save { request_id, directory, suggested_name } => {
                let chosen = self.dialogs.save(directory, suggested_name, cx);
                cx.spawn(async move |_| {
                    let chosen = chosen.await.unwrap_or(Ok(None));
                    let _ = events.send(dialog::save_result(request_id, chosen));
                })
                .detach();
            }
        }
    }

    /// Runs everything that is waiting, then updates the windows once.
    fn drain(&self, inbox: Vec<Msg>, cx: &mut App) {
        let mut effects = Effects::default();
        {
            let mut core = self.core.borrow_mut();
            for msg in inbox {
                match msg {
                    Msg::Output(key, out) => core.on_renderer_output(key, out, &mut effects),
                    Msg::PagePrepared(key, result) => {
                        for event in core.page_prepared(key, *result, &mut effects) {
                            let _ = self.events.send(event);
                        }
                    }
                    Msg::Wake => {
                        while let Ok(cmd) = self.commands.try_recv() {
                            if std::env::var_os("KARUI_TRACE").is_some() {
                                eprintln!("cmd: {}", format!("{cmd:?}").chars().take(200).collect::<String>());
                            }
                            for event in core.handle(cmd, &mut effects) {
                                let _ = self.events.send(event);
                            }
                        }
                    }
                    Msg::MainExited(_) => {}
                }
            }
        }
        for (id, wc, options) in effects.create {
            self.open(id, wc, &options, cx);
        }
        if !effects.dirty.is_empty() {
            let (mut quiet, now) = (self.quiet.borrow_mut(), Instant::now());
            for wc in &effects.dirty {
                quiet.batch(*wc, now);
            }
        }
        {
            let shown = self.shown.borrow();
            let mut touched_by_wc = std::mem::take(&mut effects.touched);
            for wc in &effects.dirty {
                if let Some(s) = shown.get(wc) {
                    let (touched, cascade) = touched_by_wc.remove(wc).unwrap_or_default();
                    s.view.update(cx, |view, cx| view.batch_applied(&touched, cascade, cx));
                }
            }
        }
        if self.bench.borrow().is_some() {
            self.report_first_screen(&effects.dirty, cx);
        }
        for (page, op) in effects.focus {
            let wc = page.wc;
            // Node ids start again with each page.
            if self.core.borrow().page_key(wc) != Some(page) {
                continue;
            }
            let view = self.shown.borrow().get(&wc).map(|s| (s.handle, s.view.clone()));
            if let Some((handle, view)) = view {
                let _ = handle.update(cx, |_, window, cx| view.update(cx, |view, cx| view.node_focus(op, window, cx)));
            }
        }
        for (wc, local_id, request) in effects.clipboard {
            let answer = match request {
                ClipboardRequest::Write(text) => {
                    cx.write_to_clipboard(ClipboardItem::new_string(text));
                    None
                }
                ClipboardRequest::Read => cx.read_from_clipboard().and_then(|item| item.text()),
            };
            self.core.borrow().clipboard_answer(wc, local_id, answer);
        }
        for request in effects.dialogs {
            self.show_dialog(request, cx);
        }
        for (wc, command) in effects.edits {
            let view = self.shown.borrow().get(&wc).map(|s| (s.handle, s.view.clone()));
            if let Some((handle, view)) = view {
                let _ = handle.update(cx, |_, window, cx| view.update(cx, |view, cx| view.edit(command, window, cx)));
            }
        }
        for (id, title) in effects.titles {
            match self.handle_of(id) {
                Some(handle) => {
                    let _ = handle.update(cx, |_, window, _| window.set_window_title(&title));
                }
                None => {
                    self.titles.borrow_mut().insert(id, title);
                }
            }
        }
        for (id, op) in effects.ops {
            if crate::interact::RECORD_DIAGNOSTICS {
                self.ops_seen.borrow_mut().push((id, op));
            }
            match op {
                WindowOp::Close | WindowOp::Destroy => self.close(id, cx),
                op => self.window_op(id, op, cx),
            }
        }
        if let Some(code) = effects.quit {
            self.exit.set(Some(code));
            cx.quit();
        }
    }

    /// Waits, on the UI executor's timer and without blocking it, until pages that drew have been
    /// quiet for [`crate::idle::QUIET`], then tells the main runtime and each such page's renderer
    /// to run a shrinking GC, then trims the malloc heap on a thread of its own. Sends only; the
    /// GCs run on the runtimes' own threads.
    fn arm_quiet_timer(self: &Rc<Self>, cx: &mut App) {
        if self.quiet_task.get() || self.quiet.borrow().next_deadline().is_none() {
            return;
        }
        self.quiet_task.set(true);
        let ui = self.clone();
        cx.spawn(async move |cx| {
            loop {
                let Some(deadline) = ui.quiet.borrow().next_deadline() else { break };
                cx.background_executor().timer(deadline.saturating_duration_since(Instant::now())).await;
                let due = ui.quiet.borrow_mut().due(Instant::now());
                let core = ui.core.borrow();
                // A page closed since it drew is not hinted (and `close` has forgotten it).
                let due: Vec<u32> = due.into_iter().filter(|wc| core.window_of(*wc).is_some()).collect();
                if !due.is_empty() {
                    let _ = ui.events.send(UiEvent::GcHint {});
                    for wc in due {
                        core.gc_hint(wc);
                    }
                    // One trim per tick, after the GCs above have had time to free memory.
                    drop(crate::idle::trim_soon(crate::idle::TRIM_DELAY));
                }
            }
            ui.quiet_task.set(false);
        })
        .detach();
    }

    /// After a batch was applied: once the page has its first screen of images, waits for the
    /// window's next frame and tells the bench how long the launch took.
    fn report_first_screen(&self, dirty: &HashSet<u32>, cx: &mut App) {
        let ready = {
            let (core, shown) = (self.core.borrow(), self.shown.borrow());
            let mut ids: Vec<u32> = dirty.iter().copied().collect();
            ids.extend(self.waiting.get().filter(|w| !dirty.contains(w)));
            let candidates: Vec<(u32, usize, bool)> = ids
                .into_iter()
                .map(|wc| {
                    let imgs = core.tree(wc).map_or(0, |t| t.count_reachable(karui_tree::Tag::Img));
                    (wc, imgs, shown.contains_key(&wc))
                })
                .collect();
            match bench::first_screen(&candidates) {
                bench::FirstScreen::Ready(wc) => shown.get(&wc).map(|s| (s.handle, s.view.clone())),
                bench::FirstScreen::WaitingForWindow(wc) => {
                    self.waiting.set(Some(wc));
                    None
                }
                bench::FirstScreen::NotYet => None,
            }
        };
        let Some((handle, view)) = ready else { return };
        let Some(options) = self.bench.borrow_mut().take() else { return };
        let errors = self.core.borrow().error_count();
        let BenchOptions { report_url, t0_ms, drive } = options;
        let url = report_url.clone();
        let _ = handle.update(cx, |_, window, _| {
            window.on_next_frame(move |_, _| {
                let since = bench::unix_ms().saturating_sub(t0_ms);
                bench::post_report_in_background(url, bench::report_body(since, errors));
            });
        });
        // Then the scripted scroll and typing, and their report.
        if let Some(spec) = drive {
            let core = self.core.clone();
            crate::bench_drive::start(handle, view, spec, cx, move |result| {
                let errors = core.try_borrow().map_or(errors, |c| c.error_count());
                bench::post_report_in_background(report_url, bench::interactive_body(&result, errors));
            });
        }
    }

    fn open(&self, id: u32, wc: u32, options: &Value, cx: &mut App) {
        let background = options.get("backgroundColor").and_then(Value::as_str).and_then(hex_color);
        let (core, shown, events) = (self.core.clone(), self.shown.clone(), self.events.clone());
        let titles = self.titles.clone();
        let opening = cx.open_window(window_options(options, &self.app_id, cx), move |window, cx| {
            if let Some(title) = titles.borrow_mut().remove(&id) {
                window.set_window_title(&title);
            }
            // A close request asks the main process; it decides, as in Electron.
            window.on_window_should_close(cx, move |_, _| {
                let _ = events.send(UiEvent::CloseRequested { id });
                false
            });
            let view = cx.new(|cx| {
                let mut view = WindowView::new(core, wc).with_background(background);
                view.attach(window, cx);
                view
            });
            record_first_frame(window);
            shown.borrow_mut().insert(wc, Shown { window_id: id, handle: window.window_handle(), view: view.clone() });
            view
        });
        let closed = self.closed.clone();
        let wake = self.wake.clone();
        cx.spawn(async move |cx| match opening.await {
            Ok(handle) => {
                // A batch that reached the first screen before the window was shown is
                // reported on this wake-up.
                let _ = wake.try_send(Msg::Wake);
                if closed.borrow_mut().remove(&id) {
                    let _ = cx.update(|cx| handle.update(cx, |_, window, _| window.remove_window()));
                }
            }
            Err(e) => exit_no_gpu(&format!("{e:#}")),
        })
        .detach();
    }

    fn handle_of(&self, id: u32) -> Option<AnyWindowHandle> {
        self.shown.borrow().values().find(|s| s.window_id == id).map(|s| s.handle)
    }

    /// What the main process asked a window to do (the core already counted it; the window's
    /// real state comes back through the view's `sync_window`).
    fn window_op(&self, id: u32, op: WindowOp, cx: &mut App) {
        let Some(handle) = self.handle_of(id) else { return };
        let _ = handle.update(cx, |_, window, _| match op {
            WindowOp::Minimize => window.minimize_window(),
            WindowOp::Maximize if !window.is_maximized() => window.zoom_window(),
            WindowOp::Unmaximize | WindowOp::Restore if window.is_maximized() => window.zoom_window(),
            WindowOp::Show | WindowOp::Focus => window.activate_window(),
            _ => {}
        });
    }

    fn close(&self, id: u32, cx: &mut App) {
        self.titles.borrow_mut().remove(&id);
        let found = {
            let mut shown = self.shown.borrow_mut();
            let wc = shown.iter().find(|(_, s)| s.window_id == id).map(|(wc, _)| *wc);
            if let Some(wc) = wc {
                self.quiet.borrow_mut().forget(wc);
            }
            wc.and_then(|wc| shown.remove(&wc))
        };
        match found {
            Some(s) => {
                let _ = s.handle.update(cx, |_, window, _| window.remove_window());
            }
            None => {
                self.closed.borrow_mut().insert(id);
            }
        }
    }
}

/// The running app: the main process on its thread, the host core, and the queue the GPUI
/// loop drains. Built by [`Host::start`]; [`Host::attach`] connects it to a GPUI `App`.
pub struct Host {
    ui: Rc<Ui>,
    inbox: async_channel::Receiver<Msg>,
    main_thread: std::thread::JoinHandle<()>,
    /// Forwards commands to the UI and prestarts pages on the way.
    cmd_thread: std::thread::JoinHandle<()>,
    exit: Rc<Cell<Option<i32>>>,
}

impl Host {
    /// Starts the main process on its own thread. No window opens until [`Host::attach`].
    pub fn start(options: AppOptions) -> anyhow::Result<Host> {
        let (msgs, inbox) = async_channel::unbounded::<Msg>();
        // The commands pass through the `karui-cmd` thread, which wakes the UI after each one (so
        // the UI drains only once a prestart for it is in place); the port's own waker does nothing.
        let (port, handle) = channel(Box::new(|| {}));
        let spec = crate::packaged::app_spec(&options.app_dir, &options.argv, options.packaged_exec.as_deref())?;
        crate::prestart::set_user_data_dir(karui_electron::default_user_data_dir(&spec.app_dir));
        let app_id = match spec.packaged {
            true => crate::packaged::window_app_id(&spec.app_dir, &spec.exec_path),
            false => "karui".to_owned(),
        };
        let exited = msgs.clone();
        let main_thread = std::thread::Builder::new().name("main-js".into()).spawn(move || {
            let code = match run_main_process(spec, port) {
                Ok(code) => code,
                Err(err) => {
                    eprintln!("karui: {err:#}");
                    1
                }
            };
            let _ = exited.try_send(Msg::MainExited(code));
        })?;

        let outputs = msgs.clone();
        let mut host_core = HostCore::new(
            handle.events.clone(),
            Arc::new(move |key, out| {
                let _ = outputs.try_send(Msg::Output(key, out));
            }),
        );
        let prepared = msgs.clone();
        host_core.set_prepared_sink(Arc::new(move |key, result| {
            let _ = prepared.try_send(Msg::PagePrepared(key, Box::new(result)));
        }));
        host_core.set_no_renderer(options.no_renderer);
        let mut prestarter = (!options.no_renderer).then(|| Prestarter::new(host_core.enable_prestart()));
        let (forward, commands) = mpsc::channel();
        let incoming = handle.commands;
        let wake = msgs.clone();
        let cmd_thread = std::thread::Builder::new().name("karui-cmd".into()).spawn(move || {
            // Ends when the main process drops its command sender.
            while let Ok(cmd) = incoming.recv() {
                if let Some(prestarter) = prestarter.as_mut() {
                    prestarter.observe(&cmd);
                }
                let _ = forward.send(cmd);
                let _ = wake.try_send(Msg::Wake);
            }
        })?;
        let core = Rc::new(RefCell::new(host_core));
        let exit = Rc::new(Cell::new(None));
        let ui = Rc::new(Ui {
            core,
            events: handle.events,
            commands,
            shown: Rc::default(),
            closed: Rc::default(),
            titles: Rc::default(),
            app_id,
            dialogs: options.dialogs.unwrap_or_else(|| Arc::new(GpuiPicker)),
            exit: exit.clone(),
            bench: RefCell::new(options.bench),
            waiting: Cell::new(None),
            wake: msgs.clone(),
            quiet: RefCell::default(),
            quiet_task: Cell::new(false),
            ops_seen: RefCell::default(),
        });
        Ok(Host { ui, inbox, main_thread, cmd_thread, exit })
    }

    /// The core, for tools that look at the trees.
    pub fn core(&self) -> Rc<RefCell<HostCore>> {
        self.ui.core.clone()
    }

    /// The window operations (window id, operation) the main process asked for (tests).
    #[doc(hidden)]
    pub fn window_ops(&self) -> Vec<(u32, WindowOp)> {
        self.ui.ops_seen.borrow().clone()
    }

    /// The open windows' handles.
    pub fn windows(&self) -> Vec<AnyWindowHandle> {
        self.ui.shown.borrow().values().map(|s| s.handle).collect()
    }

    /// Asks the main process to close every window, as the close button would.
    pub fn request_close(&self) {
        for shown in self.ui.shown.borrow().values() {
            let _ = self.ui.events.send(UiEvent::CloseRequested { id: shown.window_id });
        }
    }

    /// The exit code, once the app has quit.
    pub fn exited(&self) -> Option<i32> {
        self.exit.get()
    }

    /// Starts the command pump on `cx`: from now on the app's windows open and draw there.
    pub fn attach(&self, cx: &mut App) {
        Host::pump(self.ui.clone(), self.inbox.clone(), cx);
    }

    fn pump(ui: Rc<Ui>, inbox: async_channel::Receiver<Msg>, cx: &mut App) {
        crate::text_input::bind_keys(cx);
        cx.spawn(async move |cx| {
            // Everything queued since the last turn is applied in one update.
            while let Ok(first) = inbox.recv().await {
                let mut batch = vec![first];
                while let Ok(more) = inbox.try_recv() {
                    batch.push(more);
                }
                let main_exit = batch.iter().find_map(|m| match m {
                    Msg::MainExited(code) => Some(*code),
                    _ => None,
                });
                let _ = cx.update(|cx| {
                    ui.drain(batch, cx);
                    ui.arm_quiet_timer(cx);
                    if let Some(code) = main_exit {
                        ui.exit.set(Some(ui.exit.get().unwrap_or(code)));
                        cx.quit();
                    }
                });
            }
        })
        .detach();
    }

    /// After the window loop ended: lets the main process and the renderer threads finish and
    /// returns the exit code. This blocks, so it is only for exit, never for the event loop.
    pub fn finish(self) -> i32 {
        let Host { ui, inbox, main_thread, cmd_thread, exit } = self;
        let prestarted = ui.core.borrow().prestart_map();
        ui.core.borrow_mut().close_all();
        // A page still being prepared is taken in (and, closed as everything is, dropped) so
        // that its renderer is retired and joined below.
        let loads_deadline = Instant::now() + SHUTDOWN;
        while ui.core.borrow().loads_outstanding() > 0 && Instant::now() < loads_deadline {
            match inbox.try_recv() {
                Ok(Msg::PagePrepared(key, result)) => {
                    ui.core.borrow_mut().page_prepared(key, *result, &mut Effects::default());
                }
                Ok(_) => {}
                Err(_) => std::thread::sleep(Duration::from_millis(5)),
            }
        }
        drop(ui);
        let deadline = Instant::now() + SHUTDOWN;
        while !main_thread.is_finished() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        let main_finished = main_thread.is_finished();
        if main_finished {
            let _ = main_thread.join();
        }
        // `karui-cmd` ends once the main process is gone. After that no prestart can be inserted,
        // so what is left in the map is dropped (retired) before the renderers are joined.
        // (If the main process overran the timeout, `karui-cmd` may still be waiting for its
        // next command and is not joined; a prestart it inserts late is then not retired before
        // the process exits, which the exit code 1 below already reports.)
        if main_finished {
            let _ = cmd_thread.join();
        }
        if let Some(map) = prestarted {
            let left: Vec<_> = map.lock().unwrap().drain().collect();
            drop(left);
        }
        let renderers_joined = join_retired(SHUTDOWN);
        if !main_finished {
            eprintln!("karui: the main process did not exit within {SHUTDOWN:?} of quitting");
            return 1;
        }
        if !renderers_joined {
            eprintln!("karui: a renderer thread did not finish within {SHUTDOWN:?}");
            return 1;
        }
        exit.get().unwrap_or(0)
    }
}

/// `karui --app-dir <dir>`: HML's main process and renderer, drawn in GPUI windows. Returns
/// the process exit code.
pub fn run(options: AppOptions) -> anyhow::Result<i32> {
    let host = Host::start(options)?;
    install_gpu_panic_hook();
    gpui_platform::application()
        .with_quit_mode(QuitMode::Explicit)
        .run({
            // `run` wants 'static; the pump only needs the shared parts.
            let (ui, inbox) = (host.ui.clone(), host.inbox.clone());
            move |cx: &mut App| Host::pump(ui, inbox, cx)
        });
    // The app quit, or the user closed it, perhaps before it drew. An error's code is not 0.
    if host.exited() == Some(0)
        && let Some(packaged) = PACKAGED.get()
    {
        packaged.left_cleanly();
    }
    Ok(host.finish())
}

#[cfg(test)]
mod split_args_tests {
    use super::split_args;

    fn split(line: &str) -> (Vec<String>, Vec<String>) {
        split_args(&line.split(' ').map(str::to_owned).collect::<Vec<_>>())
    }

    #[test]
    fn a_link_is_the_apps_and_ends_karuis_flags() {
        let (own, app) = split("--headless --app-dir C:\\app nxm://a --smoke");
        assert_eq!(own, ["--headless", "--app-dir", "C:\\app"]);
        assert_eq!(app, ["nxm://a", "--smoke"]);
        let (own, app) = split("--app-dir d file.txt --bench-report http://x --no-renderer");
        assert_eq!(own, ["--app-dir", "d", "--bench-report", "http://x", "--no-renderer"]);
        assert_eq!(app, ["file.txt"]);
    }

    #[test]
    fn a_packaged_launch_keeps_only_the_headless_flags() {
        let split = |line: &str| super::split_packaged_args(&line.split(' ').map(str::to_owned).collect::<Vec<_>>());
        let (own, app) = split("--headless --no-sandbox --smoke --bench-t0 1 --close-after-first-screen nxm://a --headless");
        assert_eq!(own, ["--headless", "--close-after-first-screen"]);
        assert_eq!(app, ["--smoke", "--bench-t0", "1", "nxm://a", "--headless"]);
    }
}

#[cfg(test)]
mod reload_tests {
    use std::sync::mpsc;
    use std::time::Duration;

    use gpui::{TestAppContext, VisualTestContext};
    use karui_electron::UiCommand;
    use karui_renderer::RendererOutput;
    use karui_tree::{StyleTable, Tree, decode_batch};

    use super::*;
    use crate::commands::join_retired;

    /// Scrollers 3 and 5, inputs 11 and 13, dialogs 12 and 14.
    const NODES: &str = r#"[["c",3,"div",{"className":"scroller"}],["c",4,"div",{"className":"tall"}],["a",3,4],
        ["c",5,"div",{"className":"scroller"}],["c",6,"div",{"className":"tall"}],["a",5,6],
        ["c",11,"input",{}],["c",13,"input",{}],["c",12,"dialog",{}],["c",14,"dialog",{}],
        ["a",0,3],["a",0,5],["a",0,11],["a",0,13],["a",0,12],["a",0,14]]"#;
    const OLD_ASKS: &str = r#"[["p",11,{"__focus":true},[]],["p",3,{"__scrollTop":30},[]],["p",12,{"__open":true},[]]]"#;
    const NEW_ASKS: &str = r#"[["p",13,{"__focus":true},[]],["p",5,{"__scrollTop":40},[]],["p",14,{"__open":true},[]]]"#;
    const STYLES: &str = r#"{"classes":{
        "scroller":{"variant":"base","order":1,"decl":{"height":{"px":40},"overflowY":"scroll","flexShrink":0}},
        "tall":{"variant":"base","order":2,"decl":{"height":{"px":200},"flexShrink":0}}
    },"root":{"fontSize":14}}"#;

    /// What the page shows of the requests: focus, the scrollers' offsets, the dialogs' state.
    #[derive(Debug, PartialEq)]
    struct Shows {
        focused: Option<u64>,
        scrolled: [f32; 2],
        open: [Option<bool>; 2],
    }

    /// One drain turn in which the page on screen asks for focus, scroll and a dialog and its
    /// reload is installed. `turn` puts the messages in order, from the old page's requests, the
    /// load that finished and the new page's batch (with the new page's key).
    fn reload_in_one_turn(
        cx: &mut TestAppContext,
        name: &str,
        new_batch: &str,
        turn: impl FnOnce(Msg, Msg, Msg) -> Vec<Msg>,
    ) -> Shows {
        let dir = std::env::temp_dir().join(format!("karui-reload-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("index.html"), "<!doctype html><html><body></body></html>").unwrap();
        std::fs::write(dir.join("karui-styles.json"), STYLES).unwrap();

        let (events, _events) = tokio::sync::mpsc::unbounded_channel();
        let mut core = HostCore::new(events.clone(), Arc::new(|_, _| {}));
        let (prepared, loads) = mpsc::channel();
        core.set_prepared_sink(Arc::new(move |key, result| {
            let _ = prepared.send((key, result));
        }));
        let mut tree = Tree::new();
        tree.apply(decode_batch(NODES).unwrap()).unwrap();
        core.attach_static_page(1, 1, tree, StyleTable::from_json(STYLES).unwrap());
        let core = Rc::new(RefCell::new(core));

        let page = core.clone();
        let (view, vcx) = cx.add_window_view(|_, _| WindowView::new(page, 1));
        vcx.update(|window, _| window.activate_window());
        draw(vcx);
        let handle = vcx.update(|window, _| window.window_handle());

        let url = format!("file://{}", dir.join("index.html").display());
        let mut effects = Effects::default();
        core.borrow_mut().handle(UiCommand::LoadUrl { web_contents_id: 1, url }, &mut effects);
        let (key, result) = loads.recv_timeout(Duration::from_secs(20)).expect("the page loads");

        let (wake, _inbox) = async_channel::unbounded();
        let (_commands, commands) = mpsc::channel();
        let shown = HashMap::from([(1, Shown { window_id: 1, handle, view: view.clone() })]);
        let ui = Ui {
            core: core.clone(),
            events,
            commands,
            shown: Rc::new(RefCell::new(shown)),
            closed: Rc::default(),
            titles: Rc::default(),
            app_id: "karui".to_owned(),
            dialogs: Arc::new(GpuiPicker),
            exit: Rc::default(),
            bench: RefCell::new(None),
            waiting: Cell::new(None),
            wake,
            quiet: RefCell::default(),
            quiet_task: Cell::new(false),
            ops_seen: RefCell::default(),
        };
        let msgs = turn(
            Msg::Output(PageKey::static_page(1), RendererOutput::Batch(OLD_ASKS.into())),
            Msg::PagePrepared(key, Box::new(result)),
            Msg::Output(key, RendererOutput::Batch(new_batch.into())),
        );
        cx.update(|cx| ui.drain(msgs, cx));
        let vcx = VisualTestContext::from_window(handle, cx).into_mut();
        draw(vcx);

        let store = core.borrow().layout_store(1).expect("the page has a layout store");
        let top = |id| store.read(id, 0, Duration::ZERO).expect("published").scroll_top;
        let shows = Shows {
            focused: vcx.update(|window, app| view.read(app).focused(window, app)),
            scrolled: [top(3), top(5)],
            open: view.read_with(vcx, |v, _| [v.disclosure_open(12), v.disclosure_open(14)]),
        };
        core.borrow_mut().close_all();
        assert!(join_retired(Duration::from_secs(3)));
        let _ = std::fs::remove_dir_all(&dir);
        shows
    }

    fn draw(cx: &mut VisualTestContext) {
        for _ in 0..3 {
            cx.update(|window, _| window.refresh());
            cx.run_until_parked();
        }
    }

    #[gpui::test]
    fn an_old_pages_requests_are_dropped_by_the_turn_that_installs_the_new_page(cx: &mut TestAppContext) {
        let shows = reload_in_one_turn(cx, "old", NODES, |old, load, new| vec![old, load, new]);
        assert_eq!(shows, Shows { focused: None, scrolled: [0.0, 0.0], open: [Some(false), Some(false)] });
    }

    #[gpui::test]
    fn a_new_pages_requests_from_before_its_install_are_kept(cx: &mut TestAppContext) {
        let mut ops: Vec<Value> = serde_json::from_str(NODES).unwrap();
        ops.extend(serde_json::from_str::<Vec<Value>>(NEW_ASKS).unwrap());
        let batch = serde_json::to_string(&ops).unwrap();
        let shows = reload_in_one_turn(cx, "new", &batch, |old, load, new| vec![old, new, load]);
        assert_eq!(shows, Shows { focused: Some(13), scrolled: [0.0, 40.0], open: [Some(false), Some(true)] });
    }
}
