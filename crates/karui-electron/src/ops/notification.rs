//! `Notification`: freedesktop notifications on Linux (`notify-rust`), toasts on Windows
//! (`tauri-winrt-notification`). What happens to a shown one comes back through
//! `notificationNext()`.

use std::cell::RefCell;
use std::rc::Rc;

use karui_js::{LocalBoxFuture, OpError, OpRegistry, OpState, OpValue};
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver, UnboundedSender};

use crate::ops::app::AppInfo;

/// What happened to a notification.
#[derive(Clone, Copy)]
enum Kind {
    Show,
    Click,
    Close,
    Failed,
}

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Kind::Show => "show",
            Kind::Click => "click",
            Kind::Close => "close",
            Kind::Failed => "failed",
        }
    }
}

type Events = UnboundedSender<(u32, Kind)>;

/// The notifications' state, kept in the op state.
struct Center {
    events: Events,
    /// Taken while `notificationNext` waits on it.
    received: Option<UnboundedReceiver<(u32, Kind)>>,
    backend: imp::Backend,
}

fn center(state: &mut OpState) -> &mut Center {
    if state.extra::<Center>().is_none() {
        let (events, received) = unbounded_channel();
        state.put_extra(Center {
            events,
            received: Some(received),
            backend: imp::Backend::default(),
        });
    }
    state.extra::<Center>().expect("just stored")
}

pub(crate) fn register(registry: &mut OpRegistry) {
    registry.sync("notificationSupported", |_, _| {
        Ok(OpValue::Bool(imp::supported()))
    });
    registry.sync("notificationShow", show);
    registry.sync("notificationClose", close);
    registry.sync("notificationSetAppId", set_app_id);
    // Weak: a notification on screen does not keep the app running.
    registry.async_op_weak("notificationNext", next);
}

fn number(args: &[OpValue], i: usize) -> u32 {
    match args.get(i) {
        Some(OpValue::Number(n)) => *n as u32,
        _ => 0,
    }
}

fn text(args: &[OpValue], i: usize) -> String {
    match args.get(i) {
        Some(OpValue::String(s)) => s.clone(),
        _ => String::new(),
    }
}

/// The toast's or notification's contents.
struct Content {
    title: String,
    body: String,
    icon: String,
    /// The app's name (Linux shows it; Windows takes the AppUserModelId's).
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    app_name: String,
    /// What stands in for an unset AppUserModelId.
    #[cfg_attr(not(windows), allow(dead_code))]
    exe: String,
}

/// `notificationShow(id, title, body, icon)`: `true` when it is on its way; `show` or `failed`
/// follows.
fn show(state: &mut OpState, args: Vec<OpValue>) -> Result<OpValue, OpError> {
    let id = number(&args, 0);
    let info = state.extra::<AppInfo>();
    let app_name = info
        .as_ref()
        .and_then(|info| info.manifest.as_ref())
        .and_then(|m| m.get("productName").or_else(|| m.get("name")))
        .and_then(|v| v.as_str())
        .unwrap_or("Electron")
        .to_owned();
    let exe = info
        .map(|info| info.spec.exec_path.to_string_lossy().into_owned())
        .unwrap_or_default();
    let content = Content {
        title: text(&args, 1),
        body: text(&args, 2),
        icon: text(&args, 3),
        app_name,
        exe,
    };
    let center = center(state);
    let events = center.events.clone();
    Ok(OpValue::Bool(center.backend.show(id, content, events)))
}

/// `notificationClose(id)`: `close` follows.
fn close(state: &mut OpState, args: Vec<OpValue>) -> Result<OpValue, OpError> {
    let id = number(&args, 0);
    let center = center(state);
    center.backend.close(id, &center.events);
    Ok(OpValue::Undefined)
}

/// `notificationSetAppId(id)`: the app's AppUserModelId (Windows).
fn set_app_id(state: &mut OpState, args: Vec<OpValue>) -> Result<OpValue, OpError> {
    center(state).backend.set_app_id(text(&args, 0));
    Ok(OpValue::Undefined)
}

/// `notificationNext()`: resolves with the next `{ id, kind }`.
fn next(
    state: Rc<RefCell<OpState>>,
    _: Vec<OpValue>,
) -> LocalBoxFuture<'static, Result<OpValue, OpError>> {
    Box::pin(async move {
        let received = center(&mut state.borrow_mut()).received.take();
        let Some(mut received) = received else {
            return Err(OpError::with_code(
                "ERR_KARUI_NOTIFICATION",
                "notificationNext is already waiting",
            ));
        };
        let next = received.recv().await;
        center(&mut state.borrow_mut()).received = Some(received);
        // The center holds a sender, so the channel does not close.
        Ok(next.map_or(OpValue::Null, |(id, kind)| {
            OpValue::Object(vec![
                ("id".into(), OpValue::Number(id.into())),
                ("kind".into(), OpValue::String(kind.name().into())),
            ])
        }))
    })
}

#[cfg(target_os = "linux")]
mod imp {
    use std::collections::HashMap;
    use std::sync::mpsc;
    use std::time::Duration;

    use notify_rust::{Notification, NotificationResponse};
    use tokio::sync::oneshot;

    use super::{Content, Events, Kind};

    const PROBE_TIMEOUT: Duration = Duration::from_millis(500);

    /// Whether a notification service answers on the session bus.
    pub(super) fn supported() -> bool {
        let (tx, rx) = mpsc::channel();
        let probe = std::thread::Builder::new()
            .name("karui-notify-probe".into())
            .spawn(move || {
                let _ = tx.send(notify_rust::get_server_information().is_ok());
            });
        probe.is_ok() && rx.recv_timeout(PROBE_TIMEOUT).unwrap_or(false)
    }

    #[derive(Default)]
    pub(super) struct Backend {
        /// Tells a notification's thread to close it.
        closers: HashMap<u32, oneshot::Sender<()>>,
    }

    impl Backend {
        pub(super) fn set_app_id(&mut self, _: String) {}

        pub(super) fn show(&mut self, id: u32, content: Content, events: Events) -> bool {
            let (close, closed) = oneshot::channel();
            // Drop the entries of the threads that have ended.
            self.closers.retain(|_, close| !close.is_closed());
            self.closers.insert(id, close);
            std::thread::Builder::new()
                .name(format!("karui-notify-{id}"))
                .spawn(move || run(id, content, events, closed))
                .is_ok()
        }

        pub(super) fn close(&mut self, id: u32, _: &Events) {
            if let Some(close) = self.closers.remove(&id) {
                let _ = close.send(());
            }
        }
    }

    /// Shows one notification and waits until it is clicked or closed.
    fn run(id: u32, content: Content, events: Events, mut close: oneshot::Receiver<()>) {
        let send = |kind| {
            let _ = events.send((id, kind));
        };
        let failed = |err: &dyn std::fmt::Display| {
            eprintln!("Notification: {err}");
            send(Kind::Failed);
        };
        let runtime = match tokio::runtime::Builder::new_current_thread().build() {
            Ok(runtime) => runtime,
            Err(err) => return failed(&err),
        };
        let shown = Notification::new()
            .appname(&content.app_name)
            .summary(&content.title)
            .body(&content.body)
            .icon(&content.icon)
            // The action a click on the notification itself invokes.
            .action("default", "Open")
            .show();
        let handle = match shown {
            Ok(handle) => handle,
            Err(err) => return failed(&err),
        };
        send(Kind::Show);
        let mut response = None;
        runtime.block_on(async {
            tokio::select! {
                _ = handle.wait_for_action_async(|r| response = Some(r.clone())) => {}
                Ok(()) = &mut close => handle.close_async().await,
            }
        });
        // The server closes a notification once its action is invoked.
        if response == Some(NotificationResponse::Default) {
            send(Kind::Click);
        }
        send(Kind::Close);
    }
}

#[cfg(windows)]
mod imp {
    use std::path::Path;

    use tauri_winrt_notification::{IconCrop, Toast};

    use super::{Content, Events, Kind};

    pub(super) fn supported() -> bool {
        true
    }

    #[derive(Default)]
    pub(super) struct Backend {
        app_id: String,
    }

    impl Backend {
        pub(super) fn set_app_id(&mut self, id: String) {
            self.app_id = id;
        }

        pub(super) fn show(&mut self, id: u32, content: Content, events: Events) -> bool {
            let app_id = if self.app_id.is_empty() {
                &content.exe
            } else {
                &self.app_id
            };
            let (clicked, dismissed) = (events.clone(), events.clone());
            let mut toast = Toast::new(app_id)
                .title(&content.title)
                .text1(&content.body)
                .on_activated(move |_| {
                    let _ = clicked.send((id, Kind::Click));
                    Ok(())
                })
                .on_dismissed(move |_| {
                    let _ = dismissed.send((id, Kind::Close));
                    Ok(())
                });
            if !content.icon.is_empty() {
                toast = toast.icon(Path::new(&content.icon), IconCrop::Square, "");
            }
            let result = toast.show();
            let kind = match &result {
                Ok(()) => Kind::Show,
                Err(err) => {
                    eprintln!("Notification: {err}");
                    Kind::Failed
                }
            };
            let _ = events.send((id, kind));
            result.is_ok()
        }

        /// The crate hands out no toast to hide, so it stays until Windows dismisses it.
        pub(super) fn close(&mut self, id: u32, events: &Events) {
            let _ = events.send((id, Kind::Close));
        }
    }
}

#[cfg(not(any(target_os = "linux", windows)))]
mod imp {
    use super::{Content, Events, Kind};

    pub(super) fn supported() -> bool {
        false
    }

    #[derive(Default)]
    pub(super) struct Backend;

    impl Backend {
        pub(super) fn set_app_id(&mut self, _: String) {}

        pub(super) fn show(&mut self, id: u32, _: Content, events: Events) -> bool {
            let _ = events.send((id, Kind::Failed));
            false
        }

        pub(super) fn close(&mut self, _: u32, _: &Events) {}
    }
}
