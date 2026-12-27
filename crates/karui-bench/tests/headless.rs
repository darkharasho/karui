#![cfg(target_os = "linux")]
use karui_bench::headless::Headless;
use karui_bench::proc_tree::spawn;
use karui_secret_fakes::PrivateBus;
use std::process::Command;

fn have_cage() -> bool {
    Command::new("cage").arg("-v").output().is_ok() && PrivateBus::is_installed()
}

#[test]
fn session_serves_displays_and_stays_out_of_the_measured_tree() {
    if !have_cage() {
        eprintln!("cage not installed; skipping");
        return;
    }
    let mut h = Headless::start().unwrap();
    let env = h.env();
    assert!(env.iter().any(|(k, v)| *k == "WAYLAND_DISPLAY" && !v.is_empty()));
    assert!(env.iter().any(|(k, v)| *k == "DISPLAY" && v.starts_with(':')));
    let owner_bus = std::env::var("DBUS_SESSION_BUS_ADDRESS").ok();
    let bus_pid = h.bus_pid();
    let mut cmd = Command::new("sh");
    cmd.args(["-c", "echo \"$DBUS_SESSION_BUS_ADDRESS\" > \"$XDG_RUNTIME_DIR/seen-bus\"; sleep 30 & wait"])
        .env("DBUS_SESSION_BUS_ADDRESS", "unix:path=/owner/real/bus")
        .envs(h.env());
    let mut app = spawn(cmd).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(300));
    let seen = std::fs::read_to_string(h.runtime_dir().join("seen-bus")).unwrap();
    let seen = seen.trim();
    assert_ne!(Some(seen), owner_bus.as_deref());
    assert_ne!(seen, "unix:path=/owner/real/bus");
    let socket = seen.strip_prefix("unix:path=").unwrap_or_else(|| panic!("unexpected bus address {seen}"));
    let socket = socket.split(',').next().unwrap();
    assert!(std::path::Path::new(socket).starts_with(h.runtime_dir()), "{seen}");
    assert!(std::path::Path::new(socket).exists());
    let tree = app.tree_processes();
    assert!(tree.len() >= 2, "{tree:?}");
    h.check_excluded(&tree).unwrap();
    assert!(!tree.iter().any(|(pid, _)| *pid == h.cage_pid() || *pid == bus_pid));
    assert!(h.check_excluded(&[(bus_pid, "dbus-daemon".into())]).is_err());
    // And the check does fire when the compositor is in the list.
    assert!(h.check_excluded(&[(h.cage_pid(), "cage".into())]).is_err());
    app.kill_tree();
    let pid = h.cage_pid();
    h.shutdown();
    let stat = std::fs::read_to_string(format!("/proc/{bus_pid}/stat")).unwrap_or_default();
    assert!(stat.is_empty() || stat.contains(") Z"), "bus daemon still running: {stat}");
    assert!(!std::path::Path::new(&format!("/proc/{pid}")).exists() || {
        let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
        stat.contains(") Z") || stat.is_empty()
    });
}

/// Nothing in the session can start the owner's wallet or any other service: the bus knows none.
/// Listing what it could start comes first, so a bus that knows some fails here before it is
/// asked for one.
#[test]
fn session_bus_starts_no_services() {
    use zbus::fdo;

    if !have_cage() {
        eprintln!("cage not installed; skipping");
        return;
    }
    let h = Headless::start().unwrap();
    let address = h.env().into_iter().find(|(k, _)| *k == "DBUS_SESSION_BUS_ADDRESS").unwrap().1;
    zbus::block_on(async {
        let bus = zbus::connection::Builder::address(address.as_str()).build().await.unwrap();
        let driver = fdo::DBusProxy::new(&bus).await.unwrap();
        let startable: Vec<String> =
            driver.list_activatable_names().await.unwrap().iter().map(ToString::to_string).collect();
        assert_eq!(startable, ["org.freedesktop.DBus"], "the bus can start services");
        for name in ["org.kde.kwalletd6", "org.kde.kwalletd5", "org.freedesktop.secrets"] {
            // Both ways to start one: asking for it, and calling it.
            let started = driver.start_service_by_name(name.try_into().unwrap(), 0).await;
            assert!(matches!(started, Err(fdo::Error::ServiceUnknown(_))), "{name}: {started:?}");
            let called = bus.call_method(Some(name), "/", Some("org.freedesktop.DBus.Peer"), "Ping", &()).await;
            let unknown = matches!(&called, Err(zbus::Error::FDO(e)) if matches!(**e, fdo::Error::ServiceUnknown(_)));
            assert!(unknown, "{name}: {called:?}");
            assert!(!driver.name_has_owner(name.try_into().unwrap()).await.unwrap(), "{name} is running");
        }
    });
}

/// The session's seat has a keyboard (the bench's virtual keyboard), so the compositor gives the
/// focused window keyboard focus and toolkits that count "active" as "has keyboard focus" (GPUI on
/// Wayland) see their window active, as on a desktop.
#[test]
fn session_seat_has_a_keyboard() {
    use wayland_client::protocol::{wl_registry, wl_seat};
    use wayland_client::{Connection, Dispatch, QueueHandle, WEnum};

    #[derive(Default)]
    struct Probe {
        seat: Option<wl_seat::WlSeat>,
        caps: Option<wl_seat::Capability>,
    }
    impl Dispatch<wl_registry::WlRegistry, ()> for Probe {
        fn event(p: &mut Self, reg: &wl_registry::WlRegistry, e: wl_registry::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
            if let wl_registry::Event::Global { name, interface, .. } = e {
                if interface == "wl_seat" && p.seat.is_none() {
                    p.seat = Some(reg.bind(name, 1, qh, ()));
                }
            }
        }
    }
    impl Dispatch<wl_seat::WlSeat, ()> for Probe {
        fn event(p: &mut Self, _: &wl_seat::WlSeat, e: wl_seat::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
            if let wl_seat::Event::Capabilities { capabilities: WEnum::Value(c) } = e {
                p.caps = Some(c);
            }
        }
    }

    if !have_cage() {
        eprintln!("cage not installed; skipping");
        return;
    }
    let h = Headless::start().unwrap();
    let display = h.env().into_iter().find(|(k, _)| *k == "WAYLAND_DISPLAY").unwrap().1;
    let stream = std::os::unix::net::UnixStream::connect(h.runtime_dir().join(display)).unwrap();
    let conn = Connection::from_socket(stream).unwrap();
    let mut queue = conn.new_event_queue();
    let qh = queue.handle();
    conn.display().get_registry(&qh, ());
    let mut probe = Probe::default();
    queue.roundtrip(&mut probe).unwrap();
    queue.roundtrip(&mut probe).unwrap();
    let caps = probe.caps.expect("the seat reported its capabilities");
    assert!(caps.contains(wl_seat::Capability::Keyboard), "{caps:?}");
}
