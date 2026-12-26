//! `Notification` end to end, through `karui-electron-test`.
//!
//! Nothing here can reach the desktop's notification service: the Linux tests start a
//! `dbus-daemon` of their own, with no service activation, and give its address to the runner.
//! The inherited `DBUS_SESSION_BUS_ADDRESS` is never read. The one Windows test shows a real
//! toast, so it is `#[ignore]`d.

#[cfg(any(target_os = "linux", windows))]
mod support {
    use std::io::{BufRead, BufReader};
    use std::path::PathBuf;
    use std::process::{Child, Command, Stdio};
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::mpsc::{channel, Receiver};
    use std::time::Duration;

    pub const TIMEOUT: Duration = Duration::from_secs(20);

    /// A directory of the test's own, removed when dropped.
    pub struct TempDir(pub PathBuf);

    impl TempDir {
        pub fn new() -> TempDir {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let dir = std::env::temp_dir().join(format!(
                "karui-notification-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            TempDir(dir)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// `karui-electron-test` running a script; its stdout comes line by line.
    pub struct App {
        child: Child,
        pub lines: Receiver<String>,
        _dir: TempDir,
    }

    impl App {
        pub fn start(script: &str, env: &[(&str, &str)]) -> App {
            let dir = TempDir::new();
            let main = dir.0.join("main.js");
            std::fs::write(&main, script).unwrap();
            let mut child = Command::new(env!("CARGO_BIN_EXE_karui-electron-test"))
                .arg(&main)
                .envs(env.iter().copied())
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .spawn()
                .unwrap();
            let stdout = child.stdout.take().unwrap();
            let (tx, lines) = channel();
            std::thread::spawn(move || {
                for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                    if tx.send(line).is_err() {
                        break;
                    }
                }
            });
            App {
                child,
                lines,
                _dir: dir,
            }
        }

        pub fn line(&self) -> String {
            self.lines
                .recv_timeout(TIMEOUT)
                .expect("a line from the app")
        }

        pub fn wait(mut self) {
            let deadline = std::time::Instant::now() + TIMEOUT;
            loop {
                if let Some(status) = self.child.try_wait().unwrap() {
                    assert!(status.success(), "the app failed: {status}");
                    return;
                }
                assert!(std::time::Instant::now() < deadline, "the app did not exit");
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    }

    impl Drop for App {
        fn drop(&mut self) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use std::collections::HashMap;
    use std::io::{BufRead, BufReader};
    use std::process::{Child, Command, Stdio};
    use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
    use std::time::{Duration, Instant};

    use zbus::OwnedVariant;

    use super::support::{App, TempDir, TIMEOUT};

    const NAME: &str = "org.freedesktop.Notifications";
    const PATH: &str = "/org/freedesktop/Notifications";

    /// A session bus of the test's own. No service directories: nothing is activated on it (a
    /// stock session config would start the desktop's real notification daemon).
    struct PrivateBus {
        daemon: Child,
        address: String,
        _dir: TempDir,
    }

    impl PrivateBus {
        fn start() -> PrivateBus {
            let dir = TempDir::new();
            let config = dir.0.join("bus.conf");
            std::fs::write(
                &config,
                format!(
                    "<busconfig><type>session</type><listen>unix:dir={}</listen>\
                     <auth>EXTERNAL</auth><policy context=\"default\">\
                     <allow send_destination=\"*\" eavesdrop=\"true\"/><allow eavesdrop=\"true\"/>\
                     <allow own=\"*\"/></policy></busconfig>",
                    dir.0.display()
                ),
            )
            .unwrap();
            let mut daemon = Command::new("dbus-daemon")
                .arg(format!("--config-file={}", config.display()))
                .args(["--nofork", "--print-address=1"])
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .spawn()
                .expect("starting dbus-daemon (the dbus package)");
            let mut address = String::new();
            BufReader::new(daemon.stdout.take().unwrap())
                .read_line(&mut address)
                .unwrap();
            let address = address.trim().to_owned();
            assert!(!address.is_empty(), "dbus-daemon printed no address");
            PrivateBus {
                daemon,
                address,
                _dir: dir,
            }
        }

        fn app(&self, script: &str) -> App {
            App::start(script, &[("DBUS_SESSION_BUS_ADDRESS", &self.address)])
        }
    }

    impl Drop for PrivateBus {
        fn drop(&mut self) {
            let _ = self.daemon.kill();
            let _ = self.daemon.wait();
        }
    }

    #[derive(Debug)]
    struct Notify {
        id: u32,
        app_name: String,
        icon: String,
        summary: String,
        body: String,
        actions: Vec<String>,
    }

    enum Call {
        Notify(Notify),
        Close(u32),
    }

    struct Fake {
        calls: Sender<Call>,
        next_id: u32,
    }

    #[zbus::interface(name = "org.freedesktop.Notifications")]
    impl Fake {
        #[allow(clippy::too_many_arguments)]
        fn notify(
            &mut self,
            app_name: String,
            _replaces_id: u32,
            app_icon: String,
            summary: String,
            body: String,
            actions: Vec<String>,
            _hints: HashMap<String, OwnedVariant>,
            _expire_timeout: i32,
        ) -> u32 {
            self.next_id += 1;
            let _ = self.calls.send(Call::Notify(Notify {
                id: self.next_id,
                app_name,
                icon: app_icon,
                summary,
                body,
                actions,
            }));
            self.next_id
        }

        fn close_notification(&self, id: u32) {
            let _ = self.calls.send(Call::Close(id));
        }

        fn get_server_information(&self) -> (String, String, String, String) {
            ("fake".into(), "karui".into(), "1".into(), "1.2".into())
        }
    }

    /// The fake notification service on a private bus.
    struct Server {
        connection: zbus::Connection,
        calls: Receiver<Call>,
    }

    impl Server {
        fn start(bus: &PrivateBus) -> Server {
            let (tx, calls) = channel();
            let connection = zbus::block_on(async {
                zbus::connection::Builder::address(bus.address.as_str())
                    .serve_at(
                        PATH,
                        Fake {
                            calls: tx,
                            next_id: 40,
                        },
                    )
                    .name(NAME)
                    .build()
                    .await
            })
            .expect("the fake notification service");
            Server { connection, calls }
        }

        fn notified(&self) -> Notify {
            match self.calls.recv_timeout(TIMEOUT).expect("a Notify call") {
                Call::Notify(n) => n,
                Call::Close(id) => panic!("CloseNotification({id}) before Notify"),
            }
        }

        /// Broadcasts `signal` until the app prints a line: the app subscribes only after
        /// `Notify` returns, so one signal could be sent too early.
        fn signal_until_line<B>(&self, app: &App, signal: &str, body: &B) -> String
        where
            B: serde::Serialize + zbus::zvariant::DynamicType,
        {
            let deadline = Instant::now() + TIMEOUT;
            loop {
                zbus::block_on(
                    self.connection
                        .emit_signal(None::<&str>, PATH, NAME, signal, body),
                )
                .unwrap();
                match app.lines.recv_timeout(Duration::from_millis(50)) {
                    Ok(line) => return line,
                    Err(RecvTimeoutError::Timeout) if Instant::now() < deadline => {}
                    Err(err) => panic!("no line after {signal}: {err}"),
                }
            }
        }
    }

    /// Shows one notification and prints each of its events; exits after `close` or `failed`.
    const SCRIPT: &str = "const { app, Notification } = require('electron');\n\
        app.whenReady().then(() => {\n\
          const n = new Notification({ title: 'karui-test title', body: 'karui-test body', icon: '/karui-test/icon.png' });\n\
          for (const kind of ['show', 'click']) n.on(kind, () => console.log(kind));\n\
          for (const kind of ['close', 'failed']) n.on(kind, () => { console.log(kind); app.exit(0); });\n\
          n.show();\n\
        });\n";

    #[test]
    fn show_sends_notify_with_title_body_icon() {
        let bus = PrivateBus::start();
        let server = Server::start(&bus);
        let app = bus.app(SCRIPT);
        let notify = server.notified();
        assert_eq!(notify.app_name, "Electron");
        assert_eq!(notify.summary, "karui-test title");
        assert_eq!(notify.body, "karui-test body");
        assert_eq!(notify.icon, "/karui-test/icon.png");
        assert_eq!(notify.actions.first().map(String::as_str), Some("default"));
        assert_eq!(app.line(), "show");
    }

    #[test]
    fn server_action_invoked_emits_click() {
        let bus = PrivateBus::start();
        let server = Server::start(&bus);
        let app = bus.app(SCRIPT);
        let id = server.notified().id;
        assert_eq!(app.line(), "show");
        assert_eq!(
            server.signal_until_line(&app, "ActionInvoked", &(id, "default")),
            "click"
        );
        // A server closes a notification whose action was invoked.
        assert_eq!(app.line(), "close");
        app.wait();
    }

    #[test]
    fn server_closed_emits_close() {
        let bus = PrivateBus::start();
        let server = Server::start(&bus);
        let app = bus.app(SCRIPT);
        let id = server.notified().id;
        assert_eq!(app.line(), "show");
        assert_eq!(
            server.signal_until_line(&app, "NotificationClosed", &(id, 2u32)),
            "close"
        );
        app.wait();
    }

    #[test]
    fn close_closes_the_notification_and_emits_close() {
        let bus = PrivateBus::start();
        let server = Server::start(&bus);
        let app = bus.app(
            "const { app, Notification } = require('electron');\n\
             app.whenReady().then(() => {\n\
               const n = new Notification({ title: 'karui-test close' });\n\
               n.on('show', () => { console.log('show'); n.close(); });\n\
               n.on('close', () => { console.log('close'); app.exit(0); });\n\
               n.show();\n\
             });\n",
        );
        let id = server.notified().id;
        assert_eq!(app.line(), "show");
        match server
            .calls
            .recv_timeout(TIMEOUT)
            .expect("CloseNotification")
        {
            Call::Close(closed) => assert_eq!(closed, id),
            Call::Notify(n) => panic!("a second Notify: {n:?}"),
        }
        assert_eq!(app.line(), "close");
        app.wait();
    }

    #[test]
    fn supported_with_a_service() {
        let bus = PrivateBus::start();
        let _server = Server::start(&bus);
        let app = bus.app(
            "const { app, Notification } = require('electron');\n\
             console.log(Notification.isSupported());\n\
             app.exit(0);\n",
        );
        assert_eq!(app.line(), "true");
        app.wait();
    }

    #[test]
    fn no_service_means_unsupported() {
        let bus = PrivateBus::start();
        let app = bus.app(
            "const { app, Notification } = require('electron');\n\
             const start = Date.now();\n\
             const supported = Notification.isSupported();\n\
             console.log(supported, Date.now() - start < 600);\n\
             app.exit(0);\n",
        );
        assert_eq!(app.line(), "false true");
        app.wait();
    }
}

#[cfg(windows)]
mod windows_toast {
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    use windows::core::HSTRING;
    use windows::UI::Notifications::ToastNotificationManager;

    use super::support::App;

    const AUMID: &str = "KarUI.Test.Notification";

    /// Windows lists a desktop app's toasts only for a registered AppUserModelId: registered for
    /// the test, and removed with its history when dropped.
    struct Registration;

    impl Registration {
        const KEY: &'static str = r"HKCU\Software\Classes\AppUserModelId\KarUI.Test.Notification";

        fn new() -> Registration {
            reg(&[
                "add",
                Self::KEY,
                "/v",
                "DisplayName",
                "/d",
                "KarUI test",
                "/f",
            ]);
            Registration
        }
    }

    impl Drop for Registration {
        fn drop(&mut self) {
            let _ = ToastNotificationManager::History()
                .and_then(|h| h.ClearWithId(&HSTRING::from(AUMID)));
            reg(&["delete", Self::KEY, "/f"]);
        }
    }

    fn reg(args: &[&str]) {
        let status = Command::new("reg")
            .args(args)
            .stdout(Stdio::null())
            .status()
            .unwrap();
        assert!(status.success(), "reg {args:?}: {status}");
    }

    fn in_history(title: &str) -> windows::core::Result<bool> {
        let history =
            ToastNotificationManager::History()?.GetHistoryWithId(&HSTRING::from(AUMID))?;
        for i in 0..history.Size()? {
            let xml = history.GetAt(i)?.Content()?.GetXml()?;
            if xml.to_string().contains(title) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Shows a real toast (under its own AppUserModelId) and finds it in the toast history.
    #[test]
    #[ignore = "shows a real toast; run on a test machine"]
    fn windows_toast_lands_in_history() {
        let _registration = Registration::new();
        let title = format!("karui-test {}", std::process::id());
        let script = format!(
            "const {{ app, Notification }} = require('electron');\n\
             app.setAppUserModelId('{AUMID}');\n\
             app.whenReady().then(() => {{\n\
               const n = new Notification({{ title: '{title}', body: 'b' }});\n\
               n.on('show', () => {{ console.log('show'); setTimeout(() => app.exit(0), 500); }});\n\
               n.on('failed', (_, error) => {{ console.log('failed', error); app.exit(1); }});\n\
               n.show();\n\
             }});\n"
        );
        let app = App::start(&script, &[]);
        assert_eq!(app.line(), "show");
        app.wait();
        let deadline = Instant::now() + Duration::from_secs(3);
        while !in_history(&title).unwrap() {
            assert!(Instant::now() < deadline, "the toast is not in the history");
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}
