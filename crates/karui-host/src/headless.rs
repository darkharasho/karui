//! `karui --headless`: HML's main process and renderer run end to end on the op tree, with no
//! window drawn. The loop here is the same one GPUI mode drives from its event loop.

use std::path::PathBuf;
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use karui_electron::{channel, run_main_process, UiEvent, WindowOp};
use karui_renderer::RendererOutput;
use karui_tree::Tag;
use serde_json::Value;

use crate::commands::{HostCore, PageKey, WindowBackend, join_retired};
use crate::prestart::{PageError, PreparedPage};

/// The first screen has this many images.
pub const FIRST_SCREEN_IMGS: usize = 10;

/// How long shutdown waits for the main process and the renderer threads.
const SHUTDOWN: Duration = Duration::from_secs(3);

#[derive(Clone, Debug, Default)]
pub struct HeadlessOptions {
    pub app_dir: PathBuf,
    /// The app's own arguments (a deep link, say): `process.argv` after the app directory.
    pub argv: Vec<String>,
    /// Set on a packaged launch (`crate::packaged`): what `process.execPath` is.
    pub packaged_exec: Option<PathBuf>,
    pub exit_after_first_screen: bool,
    pub close_after_first_screen: bool,
}

enum Msg {
    /// The main process queued a command.
    Wake,
    Output(PageKey, RendererOutput),
    /// A load thread finished (`HostCore::page_prepared`).
    PagePrepared(PageKey, Box<Result<PreparedPage, PageError>>),
    /// `run_main_process` returned.
    MainExited(anyhow::Result<i32>),
}

#[derive(Default)]
struct Backend {
    quit: Option<i32>,
    batches: Vec<u32>,
}

impl WindowBackend for Backend {
    fn create(&mut self, _: u32, _: u32, _: &Value) {}
    fn op(&mut self, _: u32, _: WindowOp) {}
    fn batch_applied(&mut self, wc: u32, _: &[u64], _: karui_tree::Cascade) {
        self.batches.push(wc);
    }
    fn quit(&mut self, code: i32) {
        self.quit = Some(code);
    }
}

/// Nothing draws here: a layout read answers at once (with nothing) instead of waiting out its
/// timeout.
fn answer_layout_reads(core: &HostCore, wc: u32) {
    if let (Some(store), Some(generation)) = (core.layout_store(wc), core.layout_generation(wc)) {
        store.advance(generation);
    }
}

/// Runs the app and returns the process exit code.
pub fn run(options: HeadlessOptions) -> anyhow::Result<i32> {
    let (msgs, inbox) = mpsc::channel::<Msg>();
    let waker = {
        let msgs = msgs.clone();
        Box::new(move || {
            let _ = msgs.send(Msg::Wake);
        })
    };
    let (port, handle) = channel(waker);
    let spec = crate::packaged::app_spec(&options.app_dir, &options.argv, options.packaged_exec.as_deref())?;
    crate::prestart::set_user_data_dir(karui_electron::default_user_data_dir(&spec.app_dir));
    let exited = msgs.clone();
    let main_thread = std::thread::Builder::new()
        .name("main-js".into())
        .spawn(move || {
            let result = run_main_process(spec, port);
            let _ = exited.send(Msg::MainExited(result));
        })?;

    let prepared = Mutex::new(msgs.clone());
    let outputs = Mutex::new(msgs);
    let mut core = HostCore::new(
        handle.events.clone(),
        Arc::new(move |key, out| {
            let _ = outputs.lock().unwrap().send(Msg::Output(key, out));
        }),
    );
    core.set_prepared_sink(Arc::new(move |key, result| {
        let _ = prepared.lock().unwrap().send(Msg::PagePrepared(key, Box::new(result)));
    }));
    let mut backend = Backend::default();
    let mut printed = false;

    let mut main_code = None;
    loop {
        let Ok(msg) = inbox.recv() else {
            break;
        };
        match msg {
            Msg::Wake => {
                while let Ok(cmd) = handle.commands.try_recv() {
                    if std::env::var_os("KARUI_TRACE").is_some() {
                        eprintln!("cmd: {}", format!("{cmd:?}").chars().take(200).collect::<String>());
                    }
                    for event in core.handle(cmd, &mut backend) {
                        let _ = handle.events.send(event);
                    }
                }
            }
            Msg::Output(key, out) => {
                core.on_renderer_output(key, out, &mut backend);
                answer_layout_reads(&core, key.wc);
            }
            Msg::PagePrepared(key, result) => {
                for event in core.page_prepared(key, *result, &mut backend) {
                    let _ = handle.events.send(event);
                }
                answer_layout_reads(&core, key.wc);
            }
            Msg::MainExited(result) => {
                main_code = Some(exit_code(result));
                break;
            }
        }
        if !printed && let Some(wc) = backend.batches.last().copied() {
            let imgs = core.tree(wc).map_or(0, |t| t.count_reachable(Tag::Img));
            if imgs >= FIRST_SCREEN_IMGS {
                printed = true;
                println!(
                    "first-screen imgs={imgs} errors={} channels={}",
                    core.error_count(),
                    core.ipc_channels().join(",")
                );
                // Both flags end the run the way a user would: close the window and let the
                // app quit, so the main process is never cut off mid-write.
                if (options.exit_after_first_screen || options.close_after_first_screen)
                    && let Some(id) = core.window_of(wc)
                {
                    let _ = handle.events.send(UiEvent::CloseRequested { id });
                }
            }
        }
        backend.batches.clear();
        if backend.quit.is_some() {
            break;
        }
    }
    // The app quit (or its main process ended): let the main process finish, then every thread.
    // A page still being prepared is taken in (and, closed as everything is, dropped) so that
    // its renderer is retired and joined below.
    core.close_all();
    let deadline = Instant::now() + SHUTDOWN;
    while core.loads_outstanding() > 0 {
        let Some(left) = deadline.checked_duration_since(Instant::now()) else {
            break;
        };
        match inbox.recv_timeout(left) {
            Ok(Msg::PagePrepared(key, result)) => {
                core.page_prepared(key, *result, &mut backend);
            }
            Ok(Msg::MainExited(result)) => main_code = Some(exit_code(result)),
            Ok(_) => {}
            Err(_) => break,
        }
    }
    drop(core);
    drop(handle.events);
    let deadline = Instant::now() + SHUTDOWN;
    while main_code.is_none() {
        let Some(left) = deadline.checked_duration_since(Instant::now()) else {
            break;
        };
        match inbox.recv_timeout(left) {
            Ok(Msg::MainExited(result)) => main_code = Some(exit_code(result)),
            Ok(_) => {}
            Err(_) => break,
        }
    }
    let renderers_joined = join_retired(SHUTDOWN);
    match main_code {
        Some(code) => {
            let _ = main_thread.join();
            println!("main-exited code={code}");
            if !renderers_joined {
                eprintln!("karui: a renderer thread did not finish within {SHUTDOWN:?}");
                return Ok(1);
            }
            Ok(code)
        }
        None => {
            eprintln!("karui: the main process did not exit within {SHUTDOWN:?} of quitting");
            Ok(1)
        }
    }
}

fn exit_code(result: anyhow::Result<i32>) -> i32 {
    result.unwrap_or_else(|err| {
        eprintln!("karui: {err:#}");
        1
    })
}
