//! A headless `cage` session, so bench windows never appear on the owner's desktop. Every run of
//! both engines launches inside the one session; the bench measures only the app's own process
//! tree, never cage, Xwayland or the bus daemon.
//!
//! The session also owns a private D-Bus session bus (a `dbus-daemon` listening on a socket in the
//! session's 0700 runtime dir). Cage and every launched app get its address instead of the owner's,
//! and it starts no services, so notifications, trays, portals and wallets are never the owner's.
//! (`--visible` runs have no `Headless` session and keep the owner's bus.)
use crate::proc_tree::signal_group;
use anyhow::{anyhow, bail, Context, Result};
use karui_secret_fakes::PrivateBus;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

pub struct Headless {
    /// Kept open for the session: while it is, the seat has a keyboard.
    keyboard: Option<VirtualKeyboard>,
    cage: Child,
    bus: PrivateBus,
    runtime_dir: tempfile::TempDir,
    wayland_display: String,
    x_display: String,
}

impl Headless {
    /// Starts cage on a headless output with no input devices, in its own 0700 runtime dir, and
    /// reads back the `WAYLAND_DISPLAY` and `DISPLAY` it gives its client.
    pub fn start() -> Result<Headless> {
        use std::os::unix::fs::PermissionsExt;
        use std::os::unix::process::CommandExt;
        let runtime_dir = tempfile::tempdir()?;
        std::fs::set_permissions(runtime_dir.path(), std::fs::Permissions::from_mode(0o700))?;
        let info = runtime_dir.path().join("displays.txt");
        let bus = PrivateBus::start(runtime_dir.path()).context("starting a private D-Bus (or pass --visible)")?;
        let script = format!("echo \"$WAYLAND_DISPLAY $DISPLAY\" > '{}'; exec sleep 100000", info.display());
        let cage = Command::new("cage")
            .args(["--", "sh", "-c", &script])
            .env("XDG_RUNTIME_DIR", runtime_dir.path())
            .env("DBUS_SESSION_BUS_ADDRESS", &bus.address)
            // Cage's and Xwayland's own; the launched apps get theirs from the caller.
            .env("HOME", runtime_dir.path().join("home"))
            .env("XDG_CONFIG_HOME", runtime_dir.path().join("config"))
            .env("XDG_DATA_HOME", runtime_dir.path().join("data"))
            .env("XDG_CACHE_HOME", runtime_dir.path().join("cache"))
            .env("XDG_STATE_HOME", runtime_dir.path().join("state"))
            .env("WLR_BACKENDS", "headless")
            .env("WLR_LIBINPUT_NO_DEVICES", "1")
            .env("WLR_HEADLESS_OUTPUTS", "1")
            .env_remove("WAYLAND_DISPLAY")
            .env_remove("DISPLAY")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .process_group(0)
            .spawn()
            .context("starting cage (install it, or pass --visible)")?;
        let mut session = Headless { keyboard: None, cage, bus, runtime_dir, wayland_display: String::new(), x_display: String::new() };
        let deadline = Instant::now() + Duration::from_secs(20);
        let text = loop {
            match std::fs::read_to_string(&info) {
                Ok(t) if t.ends_with('\n') => break t,
                _ if Instant::now() > deadline => bail!("cage did not report its displays within 20 s"),
                _ => {}
            }
            if let Some(status) = session.cage.try_wait()? {
                bail!("cage exited early ({status})");
            }
            std::thread::sleep(Duration::from_millis(50));
        };
        let mut parts = text.split_whitespace();
        session.wayland_display = parts.next().ok_or_else(|| anyhow!("cage gave no WAYLAND_DISPLAY"))?.to_string();
        session.x_display = parts.next().ok_or_else(|| anyhow!("cage gave no DISPLAY (Xwayland missing?)"))?.to_string();
        // A headless seat has no keyboard, so no window could ever be focused (GPUI on Wayland
        // counts a window active only while it has keyboard focus). A virtual keyboard makes the
        // seat a desktop one: cage then gives its window keyboard focus, as a user's desktop does.
        let socket = session.runtime_dir.path().join(&session.wayland_display);
        session.keyboard = Some(VirtualKeyboard::connect(&socket, session.runtime_dir.path()).context("adding a virtual keyboard to the cage seat")?);
        Ok(session)
    }

    /// The environment that puts a launched app inside the session.
    pub fn env(&self) -> Vec<(&'static str, String)> {
        vec![
            ("DBUS_SESSION_BUS_ADDRESS", self.bus.address.clone()),
            ("XDG_RUNTIME_DIR", self.runtime_dir.path().display().to_string()),
            ("WAYLAND_DISPLAY", self.wayland_display.clone()),
            ("DISPLAY", self.x_display.clone()),
        ]
    }

    pub fn cage_pid(&self) -> u32 {
        self.cage.id()
    }

    pub fn bus_pid(&self) -> u32 {
        self.bus.pid()
    }

    pub fn runtime_dir(&self) -> &std::path::Path {
        self.runtime_dir.path()
    }

    /// Fails if any measured pid is cage or one of its own processes (Xwayland, the placeholder
    /// client). `names` pairs each measured pid with its process name.
    pub fn check_excluded(&self, measured: &[(u32, String)]) -> Result<()> {
        let cage = self.cage_pid();
        for (pid, name) in measured {
            if *pid == cage || *pid == self.bus_pid() || name == "cage" || name.starts_with("Xwayland") {
                bail!("the measured tree includes the compositor side: {name} (pid {pid})");
            }
        }
        Ok(())
    }

    /// Stops cage and everything it started (Xwayland included), then the private bus.
    pub fn shutdown(&mut self) {
        self.keyboard = None;
        stop_group(&mut self.cage);
        self.bus.stop();
    }
}

/// A `zwp_virtual_keyboard_v1` on the session's seat (US layout). It never types; it exists so the
/// seat has a keyboard. Dropping it closes the connection and the keyboard goes away.
struct VirtualKeyboard {
    _conn: wayland_client::Connection,
    _keyboard: wayland_protocols_misc::zwp_virtual_keyboard_v1::client::zwp_virtual_keyboard_v1::ZwpVirtualKeyboardV1,
}

/// The keymap the virtual keyboard announces (compiled by the compositor's xkbcommon).
const KEYMAP: &str = "xkb_keymap {\n  xkb_keycodes { include \"evdev+aliases(qwerty)\" };\n  xkb_types { include \"complete\" };\n  xkb_compat { include \"complete\" };\n  xkb_symbols { include \"pc+us+inet(evdev)\" };\n};\n";

impl VirtualKeyboard {
    fn connect(socket: &std::path::Path, dir: &std::path::Path) -> Result<VirtualKeyboard> {
        use std::os::fd::AsFd;
        use wayland_client::globals::{registry_queue_init, GlobalListContents};
        use wayland_client::protocol::{wl_registry, wl_seat};
        use wayland_client::{Connection, Dispatch, QueueHandle};
        use wayland_protocols_misc::zwp_virtual_keyboard_v1::client::{zwp_virtual_keyboard_manager_v1 as manager, zwp_virtual_keyboard_v1 as vk};

        struct State;
        impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for State {
            fn event(_: &mut Self, _: &wl_registry::WlRegistry, _: wl_registry::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {}
        }
        impl Dispatch<wl_seat::WlSeat, ()> for State {
            fn event(_: &mut Self, _: &wl_seat::WlSeat, _: wl_seat::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
        }
        impl Dispatch<manager::ZwpVirtualKeyboardManagerV1, ()> for State {
            fn event(_: &mut Self, _: &manager::ZwpVirtualKeyboardManagerV1, _: manager::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
        }
        impl Dispatch<vk::ZwpVirtualKeyboardV1, ()> for State {
            fn event(_: &mut Self, _: &vk::ZwpVirtualKeyboardV1, _: vk::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
        }

        let conn = Connection::from_socket(std::os::unix::net::UnixStream::connect(socket)?)?;
        let (globals, mut queue) = registry_queue_init::<State>(&conn)?;
        let qh = queue.handle();
        let seat: wl_seat::WlSeat = globals.bind(&qh, 1..=1, ())?;
        let manager: manager::ZwpVirtualKeyboardManagerV1 =
            globals.bind(&qh, 1..=1, ()).context("cage offers no zwp_virtual_keyboard_manager_v1")?;
        let keyboard = manager.create_virtual_keyboard(&seat, &qh, ());
        // The keymap goes by file descriptor, NUL-terminated.
        let path = dir.join("keymap.xkb");
        std::fs::write(&path, format!("{KEYMAP}\0"))?;
        let file = std::fs::File::open(&path)?;
        keyboard.keymap(1 /* WL_KEYBOARD_KEYMAP_FORMAT_XKB_V1 */, file.as_fd(), (KEYMAP.len() + 1) as u32);
        queue.roundtrip(&mut State)?;
        Ok(VirtualKeyboard { _conn: conn, _keyboard: keyboard })
    }
}

/// TERM then KILL the child's whole process group, and reap it.
fn stop_group(child: &mut Child) {
    let pgid = child.id() as libc::pid_t;
    let _ = signal_group(pgid, libc::SIGTERM);
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        if matches!(child.try_wait(), Ok(Some(_))) {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let _ = signal_group(pgid, libc::SIGKILL);
    let _ = child.wait();
}

impl Drop for Headless {
    fn drop(&mut self) {
        self.shutdown();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::process::{CommandExt, ExitStatusExt};

    #[test]
    fn stopping_one_group_leaves_another_alone() {
        let sleeper = || Command::new("sleep").arg("30").process_group(0).spawn().unwrap();
        let (mut stopped, mut other) = (sleeper(), sleeper());
        stop_group(&mut stopped);
        let status = stopped.try_wait().unwrap();
        let other_exit = other.try_wait().unwrap();
        // Clean up (by its own pid) before asserting, so a failure leaks nothing.
        let _ = other.kill();
        let _ = other.wait();
        assert_eq!(status.and_then(|s| s.signal()), Some(libc::SIGTERM));
        assert_eq!(other_exit, None, "the other group was signalled too");
    }
}
