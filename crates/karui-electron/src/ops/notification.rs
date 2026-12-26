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
    registry.sync("notificationSupported", |state, _| {
        Ok(OpValue::Bool(center(state).backend.supported()))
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
    silent: bool,
    /// The app's name (Linux shows it; Windows takes the AppUserModelId's).
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    app_name: String,
    /// What stands in for an unset AppUserModelId.
    #[cfg_attr(not(windows), allow(dead_code))]
    exe: String,
}

/// `notificationShow(id, title, body, icon, silent)`: `true` when it is on its way; `show` or `failed`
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
        silent: matches!(args.get(4), Some(OpValue::Bool(true))),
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
    //! One thread, `karui-notify`, holds the only connection to the session bus. It sends every
    //! `Notify` and reads replies and signals from that connection's one stream, in the order the
    //! bus delivers them, so nothing about a notification can arrive before it is listened for.
    //! The connection has to be the sender's: servers such as KDE Plasma address their signals
    //! to it alone, and `notify-rust` sends on a connection it does not hand out. `notify-rust`
    //! still builds the notification.

    use std::collections::HashMap;
    use std::num::NonZeroU32;
    use std::sync::mpsc;
    use std::time::Duration;

    use futures_lite::StreamExt;
    use notify_rust::{Hint, Notification};
    use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver, UnboundedSender};
    use tokio::time::{timeout, Instant};
    use zbus::{Connection, Message, MessageStream, Variant};

    use super::{Content, Events, Kind};

    const NAME: &str = "org.freedesktop.Notifications";
    const PATH: &str = "/org/freedesktop/Notifications";
    const PROBE_TIMEOUT: Duration = Duration::from_millis(500);
    /// How long a `Notify` may go unanswered (D-Bus's usual method timeout).
    const REPLY_TIMEOUT: Duration = Duration::from_secs(25);

    enum Command {
        Show {
            id: u32,
            content: Content,
            events: Events,
        },
        Close {
            id: u32,
        },
        Probe {
            answer: mpsc::Sender<bool>,
        },
    }

    #[derive(Default)]
    pub(super) struct Backend {
        /// To the `karui-notify` thread, once started. It ends when this is dropped.
        worker: Option<UnboundedSender<Command>>,
    }

    impl Backend {
        pub(super) fn set_app_id(&mut self, _: String) {}

        fn send(&mut self, command: Command) -> bool {
            if self.worker.as_ref().is_none_or(|w| w.is_closed()) {
                self.worker = start();
            }
            self.worker
                .as_ref()
                .is_some_and(|w| w.send(command).is_ok())
        }

        /// Whether a notification service answers on the session bus.
        pub(super) fn supported(&mut self) -> bool {
            let (answer, answered) = mpsc::channel();
            self.send(Command::Probe { answer })
                && answered.recv_timeout(PROBE_TIMEOUT).unwrap_or(false)
        }

        pub(super) fn show(&mut self, id: u32, content: Content, events: Events) -> bool {
            let failed = events.clone();
            let sent = self.send(Command::Show {
                id,
                content,
                events,
            });
            if !sent {
                let _ = failed.send((id, Kind::Failed));
            }
            sent
        }

        pub(super) fn close(&mut self, id: u32, _: &Events) {
            // Without a worker there is nothing on screen.
            if let Some(worker) = &self.worker {
                let _ = worker.send(Command::Close { id });
            }
        }
    }

    fn start() -> Option<UnboundedSender<Command>> {
        let (sender, commands) = unbounded_channel();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build();
        let started = runtime.and_then(|runtime| {
            std::thread::Builder::new()
                .name("karui-notify".into())
                .spawn(move || runtime.block_on(serve(commands)))
        });
        match started {
            Ok(_) => Some(sender),
            Err(err) => {
                eprintln!("Notification: {err}");
                None
            }
        }
    }

    struct Bus {
        connection: Connection,
        /// Everything the connection receives, in order.
        incoming: MessageStream,
    }

    async fn connect() -> zbus::Result<Bus> {
        let connection = Connection::session().await?;
        let incoming = MessageStream::from(&connection);
        // For the servers that broadcast their signals.
        let rule = format!("type='signal',interface='{NAME}',path='{PATH}'");
        connection
            .call_method(
                Some("org.freedesktop.DBus"),
                "/org/freedesktop/DBus",
                Some("org.freedesktop.DBus"),
                "AddMatch",
                &rule,
            )
            .await?;
        Ok(Bus {
            connection,
            incoming,
        })
    }

    /// The connection, made on first use (and again after it was lost).
    async fn connected(bus: &mut Option<Bus>, limit: Duration) -> Option<&mut Bus> {
        if bus.is_none() {
            match timeout(limit, connect()).await {
                Ok(Ok(made)) => *bus = Some(made),
                Ok(Err(err)) => eprintln!("Notification: {err}"),
                Err(_) => eprintln!("Notification: the session bus does not answer"),
            }
        }
        bus.as_mut()
    }

    /// A `Notify` the server has not answered yet.
    struct Pending {
        id: u32,
        events: Events,
        deadline: Instant,
        /// `close()` was called meanwhile.
        close: bool,
    }

    #[derive(Default)]
    struct Notifications {
        /// By the serial of the `Notify` call.
        pending: HashMap<NonZeroU32, Pending>,
        /// On screen, by the server's id.
        shown: HashMap<u32, (u32, Events)>,
    }

    impl Notifications {
        /// Everything ends: the connection is gone.
        fn clear(&mut self) {
            for (_, pending) in self.pending.drain() {
                let _ = pending.events.send((pending.id, Kind::Failed));
            }
            for (_, (id, events)) in self.shown.drain() {
                let _ = events.send((id, Kind::Close));
            }
        }

        fn expire(&mut self) {
            let now = Instant::now();
            self.pending.retain(|_, pending| {
                let waiting = pending.deadline > now;
                if !waiting {
                    let _ = pending.events.send((pending.id, Kind::Failed));
                }
                waiting
            });
        }

        async fn receive(&mut self, connection: &Connection, message: Message) {
            let header = message.header();
            if let Some(serial) = header.reply_serial() {
                let Some(pending) = self.pending.remove(&serial) else {
                    return;
                };
                let Pending {
                    id, events, close, ..
                } = pending;
                // An error reply does not deserialize as the id.
                let server_id = match message.message_type() {
                    zbus::message::Type::MethodReturn => message.body().deserialize::<u32>().ok(),
                    _ => None,
                };
                let Some(server_id) = server_id else {
                    eprintln!("Notification: {message}");
                    let _ = events.send((id, Kind::Failed));
                    return;
                };
                let _ = events.send((id, Kind::Show));
                if close {
                    dismiss(connection, server_id).await;
                    let _ = events.send((id, Kind::Close));
                } else if let Some((old, events)) = self.shown.insert(server_id, (id, events)) {
                    // A restarted server hands out its ids again.
                    let _ = events.send((old, Kind::Close));
                }
                return;
            }
            if header.interface().is_none_or(|i| i.as_str() != NAME) {
                return;
            }
            match header.member().map(|m| m.as_str()) {
                Some("ActionInvoked") => {
                    let Ok((server_id, action)) = message.body().deserialize::<(u32, String)>()
                    else {
                        return;
                    };
                    if action != "default" {
                        return;
                    }
                    if let Some((id, events)) = self.shown.remove(&server_id) {
                        // The server closes a notification once its action is invoked.
                        let _ = events.send((id, Kind::Click));
                        let _ = events.send((id, Kind::Close));
                    }
                }
                Some("NotificationClosed") => {
                    let Ok((server_id, _reason)) = message.body().deserialize::<(u32, u32)>()
                    else {
                        return;
                    };
                    if let Some((id, events)) = self.shown.remove(&server_id) {
                        let _ = events.send((id, Kind::Close));
                    }
                }
                _ => {}
            }
        }
    }

    /// Sends `Notify` and returns its serial; the reply comes in with everything else.
    async fn notify(connection: &Connection, content: &Content) -> zbus::Result<NonZeroU32> {
        let mut notification = Notification::new();
        notification
            .appname(&content.app_name)
            .summary(&content.title)
            .body(&content.body)
            .icon(&content.icon)
            // The action a click on the notification itself invokes.
            .action("default", "Open");
        if content.silent {
            notification.hint(Hint::SuppressSound(true));
        }
        let hints: HashMap<&str, Variant<'_>> = notification
            .hints
            .iter()
            .filter_map(|hint| match hint {
                Hint::SuppressSound(on) => Some(("suppress-sound", Variant::from(*on))),
                _ => None,
            })
            .collect();
        let message = Message::method_call(PATH, "Notify")
            .destination(NAME)
            .interface(NAME)
            .build(&(
                &notification.appname,
                0u32,
                &notification.icon,
                &notification.summary,
                &notification.body,
                &notification.actions,
                hints,
                i32::from(notification.timeout),
            ))?;
        connection.send(&message).await?;
        Ok(message.primary_header().serial_num())
    }

    async fn dismiss(connection: &Connection, server_id: u32) {
        let message = Message::method_call(PATH, "CloseNotification")
            .destination(NAME)
            .interface(NAME)
            .build(&server_id);
        let sent = match message {
            Ok(message) => connection.send(&message).await,
            Err(err) => Err(err),
        };
        if let Err(err) = sent {
            eprintln!("Notification: {err}");
        }
    }

    async fn serve(mut commands: UnboundedReceiver<Command>) {
        let mut bus: Option<Bus> = None;
        let mut notifications = Notifications::default();
        loop {
            let deadline = notifications.pending.values().map(|p| p.deadline).min();
            tokio::select! {
                command = commands.recv() => match command {
                    None => break,
                    Some(Command::Show { id, content, events }) => {
                        let sent = match connected(&mut bus, REPLY_TIMEOUT).await {
                            Some(bus) => notify(&bus.connection, &content)
                                .await
                                .map_err(|err| eprintln!("Notification: {err}"))
                                .ok(),
                            None => None,
                        };
                        match sent {
                            Some(serial) => {
                                let deadline = Instant::now() + REPLY_TIMEOUT;
                                let pending = Pending { id, events, deadline, close: false };
                                notifications.pending.insert(serial, pending);
                            }
                            None => {
                                let _ = events.send((id, Kind::Failed));
                            }
                        }
                    }
                    Some(Command::Close { id }) => {
                        let server_id = notifications
                            .shown
                            .iter()
                            .find_map(|(server_id, (ours, _))| (*ours == id).then_some(*server_id));
                        if let (Some(server_id), Some(bus)) = (server_id, &bus) {
                            dismiss(&bus.connection, server_id).await;
                            if let Some((_, events)) = notifications.shown.remove(&server_id) {
                                let _ = events.send((id, Kind::Close));
                            }
                        } else if let Some(pending) =
                            notifications.pending.values_mut().find(|p| p.id == id)
                        {
                            pending.close = true;
                        }
                    }
                    Some(Command::Probe { answer }) => {
                        match connected(&mut bus, PROBE_TIMEOUT).await {
                            Some(bus) => probe(bus.connection.clone(), answer),
                            None => {
                                let _ = answer.send(false);
                            }
                        }
                    }
                },
                message = async { bus.as_mut()?.incoming.next().await }, if bus.is_some() => {
                    match (message, &bus) {
                        (Some(Ok(message)), Some(bus)) => {
                            notifications.receive(&bus.connection, message).await;
                        }
                        (Some(Err(err)), _) => eprintln!("Notification: {err}"),
                        _ => {
                            notifications.clear();
                            bus = None;
                        }
                    }
                }
                () = tokio::time::sleep_until(deadline.unwrap_or_else(Instant::now)),
                    if deadline.is_some() => notifications.expire(),
            }
        }
    }

    /// Asks the server who it is, aside, so that a hung one holds nothing up. The call is
    /// dropped when its time is up.
    fn probe(connection: Connection, answer: mpsc::Sender<bool>) {
        tokio::spawn(async move {
            let asked =
                connection.call_method(Some(NAME), PATH, Some(NAME), "GetServerInformation", &());
            let answered = matches!(timeout(PROBE_TIMEOUT, asked).await, Ok(Ok(_)));
            let _ = answer.send(answered);
        });
    }
}

#[cfg(windows)]
mod imp {
    use std::path::Path;

    use tauri_winrt_notification::{IconCrop, Toast};

    use super::{Content, Events, Kind};

    #[derive(Default)]
    pub(super) struct Backend {
        app_id: String,
    }

    impl Backend {
        pub(super) fn set_app_id(&mut self, id: String) {
            self.app_id = id;
        }

        pub(super) fn supported(&mut self) -> bool {
            true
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
            if content.silent {
                toast = toast.sound(None);
            }
            // Toast XML needs an absolute path: a relative one is taken from the cwd.
            if !content.icon.is_empty() {
                if let Ok(icon) = std::path::absolute(Path::new(&content.icon)) {
                    toast = toast.icon(&icon, IconCrop::Square, "");
                }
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

    #[derive(Default)]
    pub(super) struct Backend;

    impl Backend {
        pub(super) fn set_app_id(&mut self, _: String) {}

        pub(super) fn supported(&mut self) -> bool {
            false
        }

        pub(super) fn show(&mut self, id: u32, _: Content, events: Events) -> bool {
            let _ = events.send((id, Kind::Failed));
            false
        }

        pub(super) fn close(&mut self, _: u32, _: &Events) {}
    }
}
