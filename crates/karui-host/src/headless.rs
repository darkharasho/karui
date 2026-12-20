//! `karui --headless`: HML's main process and renderer run end to end on the op tree, with no
//! window drawn. The loop here is the same one GPUI mode drives from its event loop.

use std::path::PathBuf;
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use karui_electron::{channel, run_main_process, AppSpec, UiEvent, WindowOp};
use karui_renderer::RendererOutput;
use karui_tree::Tag;
use serde_json::Value;

use crate::commands::{HostCore, WindowBackend};

/// The first screen has this many images.
pub const FIRST_SCREEN_IMGS: usize = 10;

#[derive(Clone, Debug, Default)]
pub struct HeadlessOptions {
    pub app_dir: PathBuf,
    pub exit_after_first_screen: bool,
    pub close_after_first_screen: bool,
}

enum Msg {
    /// The main process queued a command.
    Wake,
    Output(u32, RendererOutput),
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
    fn batch_applied(&mut self, wc: u32) {
        self.batches.push(wc);
    }
    fn quit(&mut self, code: i32) {
        self.quit = Some(code);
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
    let spec = AppSpec {
        app_dir: options.app_dir.canonicalize()?,
        argv: Vec::new(),
        exec_path: std::env::current_exe()?,
        cwd: std::env::current_dir()?,
    };
    let exited = msgs.clone();
    std::thread::Builder::new()
        .name("main-js".into())
        .spawn(move || {
            let result = run_main_process(spec, port);
            let _ = exited.send(Msg::MainExited(result));
        })?;

    let outputs = Mutex::new(msgs);
    let mut core = HostCore::new(
        handle.events.clone(),
        Arc::new(move |wc, out| {
            let _ = outputs.lock().unwrap().send(Msg::Output(wc, out));
        }),
    );
    let mut backend = Backend::default();
    let mut printed = false;

    let code = loop {
        let Ok(msg) = inbox.recv() else {
            break 1;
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
            Msg::Output(wc, out) => core.on_renderer_output(wc, out, &mut backend),
            Msg::MainExited(result) => {
                break match result {
                    Ok(code) => code,
                    Err(err) => {
                        eprintln!("karui: {err:#}");
                        1
                    }
                };
            }
        }
        if !printed {
            if let Some(wc) = backend.batches.drain(..).last() {
                let imgs = core.tree(wc).map_or(0, |t| t.count_reachable(Tag::Img));
                if imgs >= FIRST_SCREEN_IMGS {
                    printed = true;
                    println!(
                        "first-screen imgs={imgs} errors={} channels={}",
                        core.error_count(),
                        core.ipc_channels().join(",")
                    );
                    if options.exit_after_first_screen {
                        break 0;
                    }
                    if options.close_after_first_screen {
                        if let Some(id) = core.window_of(wc) {
                            let _ = handle.events.send(UiEvent::CloseRequested { id });
                        }
                    }
                }
            }
        }
        backend.batches.clear();
        if let Some(code) = backend.quit {
            // The app quit: let its main process finish, briefly.
            drop(core);
            let deadline = Instant::now() + Duration::from_secs(3);
            drop(handle.events);
            while let Some(left) = deadline.checked_duration_since(Instant::now()) {
                match inbox.recv_timeout(left) {
                    Ok(Msg::MainExited(_)) | Err(_) => break,
                    Ok(_) => {}
                }
            }
            return Ok(code);
        }
    };
    Ok(code)
}
