//! `safeStorage` against fake wallets, through `karui-electron-test`.
//!
//! Nothing here can reach a real wallet: every process gets the address of a `dbus-daemon` of
//! the test's own, with no service activation, and folders of its own. The fixtures are what
//! Electron 44.8.0 left behind on a first run (`docs/notes/safe-storage.md`).
#![cfg(target_os = "linux")]

use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use karui_secret_fakes::{Fake, Lock, Options, PrivateBus, Service, State};

const TIMEOUT: Duration = Duration::from_secs(30);

const KDE: &[(&str, &str)] = &[("XDG_CURRENT_DESKTOP", "KDE"), ("KDE_SESSION_VERSION", "6")];
const GNOME: &[(&str, &str)] = &[("XDG_CURRENT_DESKTOP", "GNOME")];
const BOTH: [(Service, &[(&str, &str)]); 2] = [(Service::KWallet, KDE), (Service::SecretService, GNOME)];

/// Every call that changes a store.
const WRITES: [&str; 3] = ["createFolder", "writePassword", "CreateItem"];

const UNAVAILABLE: &str = "Error while encrypting the text provided to safeStorage.encryptString. Encryption is not available.";

/// Runs the steps in its arguments and prints each result; `wait:<file>` waits for the file.
const SCRIPT: &str = r#"
const { app, safeStorage } = require('electron');
const fs = require('fs');
const steps = {
  available: () => safeStorage.isEncryptionAvailable(),
  backend: () => safeStorage.getSelectedStorageBackend(),
  encrypt: (text) => safeStorage.encryptString(text).toString('hex'),
  decrypt: (hex) => JSON.stringify(safeStorage.decryptString(Buffer.from(hex, 'hex'))),
  wait: async (file) => { while (!fs.existsSync(file)) await new Promise((r) => setTimeout(r, 10)); return 'ok'; },
};
app.whenReady().then(async () => {
  for (const step of JSON.parse(process.env.STEPS)) {
    const [name, arg] = step.split(/:(.*)/s);
    let result;
    try { result = await steps[name](arg); } catch (err) { result = err.message; }
    fs.appendFileSync(process.env.OUT, result + '\n');
  }
  app.exit(0);
});
"#;

/// A private bus and an app named `hml` with folders of its own; all of it goes when dropped.
struct Desktop {
    bus: PrivateBus,
    dir: PathBuf,
    env: &'static [(&'static str, &'static str)],
}

impl Drop for Desktop {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Desktop {
    fn new(env: &'static [(&'static str, &'static str)]) -> Desktop {
        use std::os::unix::fs::PermissionsExt;
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("karui-safe-storage-{}-{number}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for sub in ["app", "home", "config", "data", "cache", "run"] {
            std::fs::create_dir_all(dir.join(sub)).unwrap();
        }
        std::fs::set_permissions(dir.join("run"), std::fs::Permissions::from_mode(0o700)).unwrap();
        std::fs::write(dir.join("app/package.json"), r#"{"name":"hml","main":"main.js"}"#).unwrap();
        std::fs::write(dir.join("app/main.js"), SCRIPT).unwrap();
        Desktop { bus: PrivateBus::start(&dir).expect("a private bus"), dir, env }
    }

    fn fake(&self, service: Service, options: Options, state: State) -> Fake {
        Fake::with_state(&self.bus.address, service, options, state).expect("the fake's bus name")
    }

    fn command(&self, program: &Path, steps: &[&str]) -> Command {
        let mut command = Command::new(program);
        command
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .env("DBUS_SESSION_BUS_ADDRESS", &self.bus.address)
            .env("DBUS_SYSTEM_BUS_ADDRESS", "unix:path=/nonexistent")
            .env("HOME", self.dir.join("home"))
            .env("XDG_CONFIG_HOME", self.dir.join("config"))
            .env("XDG_DATA_HOME", self.dir.join("data"))
            .env("XDG_CACHE_HOME", self.dir.join("cache"))
            .env("XDG_RUNTIME_DIR", self.dir.join("run"))
            .envs(self.env.iter().copied())
            .env("STEPS", serde_json::to_string(steps).unwrap())
            .env("OUT", self.out());
        command
    }

    fn out(&self) -> PathBuf {
        self.dir.join("out.txt")
    }

    /// The results so far, one per step.
    fn results(&self) -> Vec<String> {
        let out = std::fs::read_to_string(self.out()).unwrap_or_default();
        out.lines().map(str::to_owned).collect()
    }

    fn karui(&self, steps: &[&str]) -> Vec<String> {
        self.karui_with(&[], steps)
    }

    /// `karui` with `switches` after the app, as a user's launcher would add them.
    fn karui_with(&self, switches: &[&str], steps: &[&str]) -> Vec<String> {
        let _ = std::fs::remove_file(self.out());
        let mut command = self.command(Path::new(env!("CARGO_BIN_EXE_karui-electron-test")), steps);
        let output = finish(command.arg(self.dir.join("app")).args(switches));
        self.checked(&output, steps)
    }

    /// The same app in Electron, in a headless Wayland session.
    fn electron(&self, electron: &Path, steps: &[&str]) -> Vec<String> {
        let _ = std::fs::remove_file(self.out());
        let mut command = self.command(Path::new("cage"), steps);
        command
            .env("WLR_BACKENDS", "headless")
            .env("WLR_LIBINPUT_NO_DEVICES", "1")
            .env("WLR_HEADLESS_OUTPUTS", "1")
            .env("WLR_RENDERER", "pixman")
            .arg("--")
            .arg(electron)
            .args(["--no-sandbox", "--disable-gpu"])
            .arg(self.dir.join("app"));
        let output = finish(&mut command);
        self.checked(&output, steps)
    }

    fn checked(&self, output: &Output, steps: &[&str]) -> Vec<String> {
        let results = self.results();
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{}\n{stderr}", output.status);
        assert_eq!(results.len(), steps.len(), "{results:?}\n{stderr}");
        results
    }
}

/// Runs the command to its end, or kills it when it takes too long.
fn finish(command: &mut Command) -> Output {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let deadline = Instant::now() + TIMEOUT;
    while child.try_wait().unwrap().is_none() {
        if Instant::now() > deadline {
            let _ = child.kill();
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    child.wait_with_output().unwrap()
}

/// What Electron's first run left in the store, and the `probe` it encrypted.
fn recorded(service: Service) -> (State, String) {
    let name = match service {
        Service::KWallet => "kwallet.json",
        Service::SecretService => "secret-service.json",
    };
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/safe_storage").join(name);
    let json: serde_json::Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    let mut state: State = serde_json::from_value(json["state"].clone()).unwrap();
    state.calls.clear();
    (state, json["probe"].as_str().unwrap().to_owned())
}

fn locked(lock: Lock) -> Options {
    Options { lock, ..Options::default() }
}

fn writes(state: &State) -> Vec<&String> {
    state.calls.iter().filter(|call| WRITES.iter().any(|w| call.starts_with(w))).collect()
}

/// Nothing was written, and the entries are what they were.
fn assert_untouched(fake: &Fake, before: &State) {
    let after = fake.state();
    assert_eq!(writes(&after), Vec::<&String>::new());
    assert_eq!((&after.folders, &after.entries), (&before.folders, &before.entries));
}

fn reads_what_electron_wrote(service: Service, env: &'static [(&str, &str)], backend: &str) {
    let desktop = Desktop::new(env);
    let (state, probe) = recorded(service);
    let fake = desktop.fake(service, Options::default(), state.clone());
    let results = desktop.karui(&["available", "backend", &format!("decrypt:{probe}"), "encrypt:probe"]);
    // The format has no salt, so the same key gives the same bytes.
    assert_eq!(results, ["true", backend, "\"probe\"", &probe]);
    assert_untouched(&fake, &state);
}

#[test]
fn reads_what_electron_wrote_in_kwallet() {
    reads_what_electron_wrote(Service::KWallet, KDE, "kwallet6");
}

#[test]
fn reads_what_electron_wrote_in_the_secret_service() {
    reads_what_electron_wrote(Service::SecretService, GNOME, "gnome_libsecret");
}

/// Set `KARUI_ELECTRON` to an Electron 44.8.0 binary to run this.
#[test]
fn electron_reads_what_karui_wrote() {
    let Some(electron) = std::env::var_os("KARUI_ELECTRON").map(PathBuf::from) else {
        println!("SKIPPED: KARUI_ELECTRON is not set");
        return;
    };
    for (service, env) in BOTH {
        let desktop = Desktop::new(env);
        let fake = desktop.fake(service, Options::default(), State::default());
        let ours = desktop.karui(&["encrypt:probe"]).remove(0);
        let entries = fake.state().entries;
        let results = desktop.electron(&electron, &[&format!("decrypt:{ours}"), "encrypt:probe"]);
        assert_eq!(results, ["\"probe\"", &ours], "{service:?}");
        // Electron found KarUI's entry and did not make its own.
        assert!(entries.iter().all(|entry| fake.state().entries.contains(entry)), "{service:?}");
    }
}

/// The entry is Electron's, except for the password. Not the `Chrome Safe Storage Control` item:
/// Electron writes it, on every run, only to find out whether the keyring is unlocked.
#[test]
fn a_first_run_creates_the_entry_electron_would() {
    for (service, env) in BOTH {
        let desktop = Desktop::new(env);
        let fake = desktop.fake(service, Options::default(), State::default());
        // Asking is not enough to create it.
        assert_eq!(desktop.karui(&["available", "decrypt:"]), ["true", "\"\""]);
        assert_untouched(&fake, &State::default());

        let results = desktop.karui(&["encrypt:probe", "available"]);
        assert!(results[0].starts_with("763131"), "{service:?}: {results:?}");
        let (mut ours, (mut electrons, _)) = (fake.state(), recorded(service));
        electrons.entries.retain(|entry| entry.name != "Chrome Safe Storage Control");
        assert_eq!(ours.entries.len(), 1);
        for state in [&mut ours, &mut electrons] {
            // Base64 of 16 bytes.
            let password = std::mem::take(&mut state.entries[0].password);
            assert!(password.len() == 24 && password.ends_with("=="), "{service:?}");
        }
        assert_eq!((ours.folders, ours.entries), (electrons.folders, electrons.entries));

        // And the next run reads it.
        assert_eq!(desktop.karui(&[&format!("decrypt:{}", results[0])]), ["\"probe\""]);
        assert_eq!(fake.state().entries.len(), 1);
    }
}

fn unavailable_and_nothing_is_written(options: Options) {
    for (service, env) in BOTH {
        // With an entry, and without one.
        for state in [recorded(service).0, State::default()] {
            let desktop = Desktop::new(env);
            let fake = desktop.fake(service, options.clone(), state.clone());
            let results = desktop.karui(&["available", "encrypt:probe"]);
            assert_eq!(results, ["false", UNAVAILABLE], "{service:?}");
            assert_untouched(&fake, &state);
        }
    }
}

#[test]
fn a_locked_store_is_unavailable_and_nothing_is_written() {
    unavailable_and_nothing_is_written(locked(Lock::Locked));
}

#[test]
fn a_refused_prompt_is_unavailable_and_nothing_is_written() {
    unavailable_and_nothing_is_written(locked(Lock::Refuse));
}

/// One prompt a run: the app may ask whether encryption is available as often as it likes.
#[test]
fn a_refused_prompt_is_not_shown_again() {
    for (service, env, prompt) in [(Service::KWallet, KDE, "open("), (Service::SecretService, GNOME, "Prompt(")] {
        let desktop = Desktop::new(env);
        let fake = desktop.fake(service, locked(Lock::Refuse), recorded(service).0);
        assert_eq!(desktop.karui(&["available", "available", "encrypt:probe"])[..2], ["false", "false"]);
        let prompts = fake.state().calls.iter().filter(|call| call.starts_with(prompt)).count();
        assert_eq!(prompts, 1, "{service:?}");
    }
}

#[test]
fn unlocking_at_the_prompt_works() {
    for (service, env) in BOTH {
        let desktop = Desktop::new(env);
        let (state, probe) = recorded(service);
        let fake = desktop.fake(service, locked(Lock::Accept), state.clone());
        assert_eq!(desktop.karui(&["available", &format!("decrypt:{probe}")]), ["true", "\"probe\""]);
        assert_untouched(&fake, &state);
    }
}

#[test]
fn an_error_from_the_store_is_not_read_as_no_entry() {
    let kwallet = ["isEnabled", "networkWallet", "open", "hasFolder", "hasEntry", "readPassword"];
    let secret_service = ["OpenSession", "SearchItems", "GetSecrets"];
    let cases = kwallet.map(|method| (Service::KWallet, KDE, method)).into_iter();
    for (service, env, method) in cases.chain(secret_service.map(|m| (Service::SecretService, GNOME, m))) {
        let desktop = Desktop::new(env);
        let (state, probe) = recorded(service);
        let options = Options { fail: Some(method.to_owned()), ..Options::default() };
        let fake = desktop.fake(service, options, state.clone());
        let results = desktop.karui(&["available", "encrypt:probe", &format!("decrypt:{probe}")]);
        assert_eq!(results[..2], ["false", UNAVAILABLE], "{method}");
        assert!(results[2].ends_with("Decryption is not available."), "{method}");
        assert_untouched(&fake, &state);
    }
}

/// Errors while there is no entry, and an entry that reads as an empty password (what
/// `readPassword` answers when it fails; Electron replaces such an entry).
#[test]
fn a_doubtful_answer_creates_nothing() {
    let mut empty = recorded(Service::KWallet).0;
    empty.entries[0].password.clear();
    let failing = |method: &str| Options { fail: Some(method.to_owned()), ..Options::default() };
    let cases = [
        (Service::KWallet, KDE, Options::default(), empty),
        (Service::KWallet, KDE, failing("hasFolder"), State::default()),
        (Service::KWallet, KDE, failing("isOpen"), State::default()),
        (Service::SecretService, GNOME, failing("SearchItems"), State::default()),
        (Service::SecretService, GNOME, failing("ReadAlias"), State::default()),
    ];
    for (service, env, options, state) in cases {
        let desktop = Desktop::new(env);
        let fake = desktop.fake(service, options.clone(), state.clone());
        assert_eq!(desktop.karui(&["available", "encrypt:probe"]), ["false", UNAVAILABLE], "{:?}", options.fail);
        assert_untouched(&fake, &state);
    }
}

#[test]
fn unlocking_later_in_the_same_run_works() {
    for (service, env) in BOTH {
        let desktop = Desktop::new(env);
        let (state, probe) = recorded(service);
        let fake = desktop.fake(service, locked(Lock::Refuse), state);
        let unlocked = desktop.dir.join("unlocked");
        std::thread::scope(|scope| {
            let run = scope.spawn(|| {
                let wait = format!("wait:{}", unlocked.display());
                desktop.karui(&["available", &wait, "available", &format!("decrypt:{probe}")])
            });
            let deadline = Instant::now() + TIMEOUT;
            while desktop.results().is_empty() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(10));
            }
            fake.set_lock(Lock::Unlocked);
            std::fs::write(&unlocked, "").unwrap();
            assert_eq!(run.join().unwrap(), ["false", "ok", "true", "\"probe\""], "{service:?}");
        });
    }
}

/// KWallet's entry is shared by every Chromium app; the Secret Service's is the app's own, and
/// another app's is left alone.
#[test]
fn an_existing_shared_entry_is_never_rewritten() {
    let (state, _) = recorded(Service::KWallet);
    let desktop = Desktop::new(KDE);
    let fake = desktop.fake(Service::KWallet, Options::default(), state.clone());
    for _ in 0..2 {
        assert!(desktop.karui(&["encrypt:secret"])[0].starts_with("763131"));
    }
    assert_untouched(&fake, &state);

    let (mut state, _) = recorded(Service::SecretService);
    for entry in &mut state.entries {
        entry.attributes.insert("application".into(), "another-app".into());
    }
    let desktop = Desktop::new(GNOME);
    let fake = desktop.fake(Service::SecretService, Options::default(), state.clone());
    assert!(desktop.karui(&["encrypt:secret"])[0].starts_with("763131"));
    let after = fake.state().entries;
    assert_eq!(after[..state.entries.len()], state.entries);
    assert_eq!(after.len(), state.entries.len() + 1);
}

/// A desktop Chromium knows no store for, even with one running.
#[test]
fn no_secret_service_means_basic_text() {
    let desktop = Desktop::new(&[]);
    let fake = desktop.fake(Service::SecretService, Options::default(), State::default());
    assert_eq!(desktop.karui(&["available", "backend", "encrypt:probe"]), ["false", "basic_text", UNAVAILABLE]);
    assert_eq!(fake.state().calls, Vec::<String>::new());
}

/// The desktop decides the backend, whether or not its store runs (as Electron).
#[test]
fn a_missing_service_is_unavailable() {
    for (env, backend) in [(KDE, "kwallet6"), (GNOME, "gnome_libsecret")] {
        let desktop = Desktop::new(env);
        assert_eq!(desktop.karui(&["available", "backend", "encrypt:probe"]), ["false", backend, UNAVAILABLE]);
    }
}

#[test]
fn the_password_store_switch_chooses_the_store() {
    let desktop = Desktop::new(&[]);
    let (state, probe) = recorded(Service::SecretService);
    let _fake = desktop.fake(Service::SecretService, Options::default(), state);
    let results = desktop.karui_with(&["--password-store=gnome-libsecret"], &["backend", &format!("decrypt:{probe}")]);
    assert_eq!(results, ["gnome_libsecret", "\"probe\""]);
}

/// Electron 44.8.0's answers (the `text` of the unavailable errors aside).
#[test]
fn odd_values_get_electrons_answers() {
    let desktop = Desktop::new(KDE);
    let _fake = desktop.fake(Service::KWallet, Options::default(), recorded(Service::KWallet).0);
    let bad = "Error while decrypting the ciphertext provided to safeStorage.decryptString.";
    let unprefixed = format!("{bad} Ciphertext does not appear to be encrypted.");
    let results = desktop.karui(&[
        "encrypt:",
        "decrypt:",
        "decrypt:763130",
        "decrypt:763131",
        "decrypt:78",
        "decrypt:706c61696e2074657874",
        "decrypt:763131ac8f5b914082f4c8fbc773ec18de8714", // another key's
        "decrypt:7631306633ee6870567f4b154025812c858a43", // the fixed password's
    ]);
    assert_eq!(results, ["", "\"\"", bad, bad, &unprefixed, &unprefixed, bad, "\"probe\""]);
}
