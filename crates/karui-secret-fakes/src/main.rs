//! `karui-secret-fakes --kwallet|--secret-service [--locked | --refuse | --accept]
//! [--fail <method>] [--state <json>]`: claims the service's name on the session bus, prints
//! `ready` and serves until it is killed or its stdin closes.

#[cfg(target_os = "linux")]
fn main() {
    use std::io::Read;

    use karui_secret_fakes::{Fake, Lock, Options, Service};

    let mut service = None;
    let mut options = Options::default();
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--kwallet" => service = Some(Service::KWallet),
            "--secret-service" => service = Some(Service::SecretService),
            "--locked" => options.lock = Lock::Locked,
            "--refuse" => options.lock = Lock::Refuse,
            "--accept" => options.lock = Lock::Accept,
            "--fail" => options.fail = Some(args.next().expect("--fail <method>")),
            "--state" => options.state = Some(args.next().expect("--state <json>").into()),
            other => panic!("unknown argument {other}"),
        }
    }
    let service = service.expect("--kwallet or --secret-service");
    let address = std::env::var("DBUS_SESSION_BUS_ADDRESS").expect("a private session bus");
    let _fake = Fake::start(&address, service, options).expect("claiming the service's name");
    println!("ready");
    let _ = std::io::stdin().read_to_end(&mut Vec::new());
}

#[cfg(not(target_os = "linux"))]
fn main() {}
