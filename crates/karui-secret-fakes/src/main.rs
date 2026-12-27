//! `karui-secret-fakes --address <bus> --kwallet|--secret-service [--locked | --refuse | --accept]
//! [--fail <method>] [--state <json>]`: claims the service's name on the bus at that address,
//! prints `ready` and serves until it is killed or its stdin closes.
//!
//! The address has to be given: taken from the environment, it would be the desktop's own bus,
//! whose apps would then keep their real passwords in a fake.

#[cfg(target_os = "linux")]
fn main() {
    use std::io::Read;

    use karui_secret_fakes::{Fake, Lock, Options, Service, Upset};

    let (mut address, mut service) = (None, None);
    let mut options = Options::default();
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--address" => address = Some(args.next().expect("--address <bus>")),
            "--kwallet" => service = Some(Service::KWallet),
            "--secret-service" => service = Some(Service::SecretService),
            "--locked" => options.lock = Lock::Locked,
            "--refuse" => options.lock = Lock::Refuse,
            "--accept" => options.lock = Lock::Accept,
            "--fail" => {
                options.upsets.push((args.next().expect("--fail <method>"), Upset::Fail));
            }
            "--state" => options.state = Some(args.next().expect("--state <json>").into()),
            other => panic!("unknown argument {other}"),
        }
    }
    let address = address.expect("--address <bus>, of a private bus");
    let service = service.expect("--kwallet or --secret-service");
    let _fake = Fake::start(&address, service, options).expect("claiming the service's name");
    println!("ready");
    let _ = std::io::stdin().read_to_end(&mut Vec::new());
}

#[cfg(not(target_os = "linux"))]
fn main() {}
