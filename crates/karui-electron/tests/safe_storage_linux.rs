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

use karui_secret_fakes::{Entry, Fake, Lock, Options, PrivateBus, Service, State, Upset, OTHER};

const TIMEOUT: Duration = Duration::from_secs(60);

const KDE: &[(&str, &str)] = &[("XDG_CURRENT_DESKTOP", "KDE"), ("KDE_SESSION_VERSION", "6")];
const GNOME: &[(&str, &str)] = &[("XDG_CURRENT_DESKTOP", "GNOME")];
const BOTH: [(Service, &[(&str, &str)]); 2] = [(Service::KWallet, KDE), (Service::SecretService, GNOME)];

/// Every call that changes a store.
const WRITES: [&str; 5] = ["createFolder", "writePassword", "renameEntry", "removeEntry", "CreateItem"];

const UNAVAILABLE: &str = "Error while encrypting the text provided to safeStorage.encryptString. Encryption is not available.";

const UNREADABLE: &str = "Error while decrypting the ciphertext provided to safeStorage.decryptString. Decryption is not available.";

const BAD: &str = "Error while decrypting the ciphertext provided to safeStorage.decryptString.";

/// Runs the steps in its arguments and prints each result; `wait:<file>` waits for the file, and
/// `reread` decrypts the value encrypted last.
const SCRIPT: &str = r#"
const { app, safeStorage } = require('electron');
const fs = require('fs');
let last;
const steps = {
  available: () => safeStorage.isEncryptionAvailable(),
  backend: () => safeStorage.getSelectedStorageBackend(),
  encrypt: (text) => (last = safeStorage.encryptString(text)).toString('hex'),
  reread: () => JSON.stringify(safeStorage.decryptString(last)),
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
            // Not through Xwayland: Ubuntu's cage can abort when an X11 window goes away.
            .args(["--no-sandbox", "--disable-gpu", "--ozone-platform=wayland"])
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

fn upset(upsets: &[(&str, Upset)]) -> Options {
    let upsets = upsets.iter().map(|(method, upset)| ((*method).to_owned(), upset.clone())).collect();
    Options { upsets, ..Options::default() }
}

/// These methods answer "no", as kwalletd's do when it cannot reach its own store.
fn saying_no(methods: &[&str]) -> Options {
    upset(&methods.iter().map(|method| (*method, Upset::SayNo)).collect::<Vec<_>>())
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
        let fake = desktop.fake(service, upset(&[(method, Upset::Fail)]), state.clone());
        let results = desktop.karui(&["available", "encrypt:probe", &format!("decrypt:{probe}")]);
        assert_eq!(results[..2], ["false", UNAVAILABLE], "{method}");
        assert_eq!(results[2], UNREADABLE, "{method}");
        assert_untouched(&fake, &state);
    }
}

/// Errors while there is no entry, and an entry that reads as an empty password (what
/// `readPassword` answers when it fails; Electron replaces such an entry).
#[test]
fn a_doubtful_answer_creates_nothing() {
    let mut empty = recorded(Service::KWallet).0;
    empty.entries[0].password.clear();
    let failing = |method: &str| upset(&[(method, Upset::Fail)]);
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
        assert_eq!(desktop.karui(&["available", "encrypt:probe"]), ["false", UNAVAILABLE], "{:?}", options.upsets);
        assert_untouched(&fake, &state);
    }
}

/// KWallet 6.33.0 answers a read it could not do as if there were nothing. The entry stays, and is
/// used when any other answer shows it.
#[test]
fn a_read_that_fails_quietly_never_costs_the_entry() {
    let (state, probe) = recorded(Service::KWallet);
    for (methods, encrypted) in [
        (&["hasFolder"][..], &*probe),
        (&["hasEntry"], &probe),
        (&["hasFolder", "hasEntry"], &probe),
        (&["readPassword"], UNAVAILABLE),
        (&["hasEntry", "entryList"], UNAVAILABLE),
        (&["hasEntry", "readPassword"], UNAVAILABLE),
        (&["hasFolder", "hasEntry", "entryList", "readPassword"], UNAVAILABLE),
    ] {
        let desktop = Desktop::new(KDE);
        let fake = desktop.fake(Service::KWallet, saying_no(methods), state.clone());
        assert_eq!(desktop.karui(&["encrypt:probe"]), [encrypted], "{methods:?}");
        assert_eq!(fake.state().entries, state.entries, "{methods:?}");
    }
}

/// The key an old value needs is gone for good, say after a wallet reset. New values still work,
/// in this run and the next.
#[test]
fn after_the_key_is_removed_new_secrets_can_be_stored() {
    for (service, env) in BOTH {
        let (recorded, probe) = recorded(service);
        let decrypt = format!("decrypt:{probe}");
        // The entry is gone, or KWallet's folder with it.
        for state in [State { entries: Vec::new(), ..recorded }, State::default()] {
            let desktop = Desktop::new(env);
            let fake = desktop.fake(service, Options::default(), state);
            let results = desktop.karui(&[&decrypt, "available", &decrypt, "encrypt:probe", "reread", &decrypt]);
            assert_eq!(results[..3], [BAD, "true", BAD], "{service:?}");
            assert!(results[3].starts_with("763131") && results[3] != probe, "{service:?}");
            assert_eq!(results[4..], ["\"probe\"", BAD], "{service:?}");

            let next = desktop.karui(&[&decrypt, "available", &format!("decrypt:{}", results[3]), "encrypt:probe"]);
            assert_eq!(next, [BAD, "true", "\"probe\"", &results[3]], "{service:?}");
            assert_eq!(fake.state().entries.len(), 1, "{service:?}");
        }
    }
}

/// Reading alone creates no entry, and asks for the proof once a run.
#[test]
fn an_unreadable_value_is_proof_tested_once_and_leaves_no_entry() {
    let decrypt = format!("decrypt:{}", recorded(Service::KWallet).1);
    let desktop = Desktop::new(KDE);
    let fake = desktop.fake(Service::KWallet, Options::default(), State::default());
    assert_eq!(desktop.karui(&[&decrypt, &decrypt, "available"]), [BAD, BAD, "true"]);
    let state = fake.state();
    assert_eq!(state.entries, []);
    assert_eq!(state.calls.iter().filter(|call| call.starts_with("writePassword")).count(), 1);
}

/// An app may delete a value it cannot read while encryption is available. So when the wallet
/// cannot prove that it has no entry, encryption is unavailable instead.
#[test]
fn an_entry_that_may_be_there_makes_encryption_unavailable() {
    let (state, probe) = recorded(Service::KWallet);
    let decrypt = format!("decrypt:{probe}");
    // The list shows the entry that the search missed.
    let desktop = Desktop::new(KDE);
    let fake = desktop.fake(Service::KWallet, saying_no(&["hasEntry"]), state.clone());
    assert_eq!(desktop.karui(&[&decrypt, "available", "encrypt:probe"]), ["\"probe\"", "true", &probe]);
    assert_eq!(fake.state().entries, state.entries);

    for (methods, state) in [
        (&["hasEntry", "entryList"][..], &state),
        (&["hasEntry", "readPassword"], &state),
        (&["hasEntry", "writePassword"], &state),
        (&["hasFolder", "hasEntry", "entryList", "readPassword"], &state),
        (&["entryList"], &State::default()),
        (&["createFolder"], &State::default()),
    ] {
        let desktop = Desktop::new(KDE);
        let fake = desktop.fake(Service::KWallet, saying_no(methods), state.clone());
        let results = desktop.karui(&["available", &decrypt, "available", "encrypt:probe", &decrypt]);
        assert_eq!(results, ["true", UNREADABLE, "false", UNAVAILABLE, UNREADABLE], "{methods:?}");
        let after = fake.state();
        assert_eq!(after.entries, state.entries, "{methods:?}");
        assert!(after.calls.iter().filter(|call| call.starts_with("writePassword")).count() <= 1, "{methods:?}");
    }
}

/// The same run goes on as usual once a lookup finds the entry.
#[test]
fn an_entry_found_later_makes_encryption_available_again() {
    let desktop = Desktop::new(KDE);
    let (state, probe) = recorded(Service::KWallet);
    let fake = desktop.fake(Service::KWallet, saying_no(&["hasEntry", "entryList"]), state.clone());
    let working = desktop.dir.join("working");
    std::thread::scope(|scope| {
        let run = scope.spawn(|| {
            let (decrypt, wait) = (format!("decrypt:{probe}"), format!("wait:{}", working.display()));
            desktop.karui(&[&decrypt, "available", &wait, "available", &decrypt, "encrypt:probe"])
        });
        let deadline = Instant::now() + TIMEOUT;
        while desktop.results().len() < 2 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        drop(fake);
        let fake = desktop.fake(Service::KWallet, Options::default(), state.clone());
        std::fs::write(&working, "").unwrap();
        let results = run.join().unwrap();
        assert_eq!(results, [UNREADABLE, "false", "ok", "true", "\"probe\"", &probe]);
        assert_untouched(&fake, &state);
    });
}

/// A temporary entry stays when it cannot be removed. The next proof removes it, whether it is
/// for reading or for writing, and nothing else of a similar name.
#[test]
fn leftover_temporary_entries_are_removed_by_a_later_proof() {
    let named = |folder: &str, name: &str| Entry { folder: folder.into(), name: name.into(), ..Entry::default() };
    let leftover = "KarUI 0123456789abcdef0123456789abcdef";
    let others = [
        named("Chromium Keys", "KarUI notes"),
        named("Chromium Keys", "KarUI 0123456789abcdef"),
        named("Passwords", leftover),
    ];
    let mut entries = others.to_vec();
    entries.push(named("Chromium Keys", leftover));
    let state = State { folders: vec!["Chromium Keys".into(), "Passwords".into()], entries, calls: Vec::new() };
    let decrypt = format!("decrypt:{}", recorded(Service::KWallet).1);

    let desktop = Desktop::new(KDE);
    let fake = desktop.fake(Service::KWallet, saying_no(&["removeEntry"]), state);
    desktop.karui(&[&decrypt]);
    let left = fake.state();
    assert_eq!(left.entries.len(), others.len() + 2);
    drop(fake);

    // Without proof, nothing is removed but this run's own.
    let fake = desktop.fake(Service::KWallet, saying_no(&["entryList"]), left.clone());
    desktop.karui(&[&decrypt]);
    assert_eq!(fake.state().entries, left.entries);
    drop(fake);

    for (step, created) in [(&*decrypt, 0), ("encrypt:probe", 1)] {
        let fake = desktop.fake(Service::KWallet, Options::default(), left.clone());
        desktop.karui(&[step]);
        let after = fake.state().entries;
        assert_eq!((&after[..others.len()], after.len()), (&others[..], others.len() + created), "{step}");
    }
}

/// Values that say nothing about an entry do not stop a first run from creating it.
#[test]
fn a_first_run_can_store_a_secret_after_reading_other_values() {
    const FIXED: &str = "decrypt:7631306633ee6870567f4b154025812c858a43";
    for (service, env) in BOTH {
        let desktop = Desktop::new(env);
        let fake = desktop.fake(service, Options::default(), State::default());
        let results = desktop.karui(&["decrypt:", FIXED, "decrypt:78", "available", "encrypt:probe"]);
        assert_eq!((&*results[0], &*results[1], &*results[3]), ("\"\"", "\"probe\"", "true"), "{service:?}");
        assert!(results[4].starts_with("763131"), "{service:?}: {results:?}");
        assert_eq!(fake.state().entries.len(), 1, "{service:?}");
    }
}

/// Another Chromium app creates the shared entry while KarUI does: its password is the one kept
/// and used.
#[test]
fn an_entry_that_appears_meanwhile_is_kept_and_used() {
    let (state, probe) = recorded(Service::KWallet);
    let theirs = &state.entries[0];
    for method in ["createFolder", "writePassword", "entryList", "renameEntry"] {
        let desktop = Desktop::new(KDE);
        let options = upset(&[(method, Upset::Appear(theirs.clone()))]);
        let fake = desktop.fake(Service::KWallet, options, State::default());
        assert_eq!(desktop.karui(&["encrypt:probe"]), [&*probe], "{method}");
        assert_eq!(fake.state().entries, state.entries, "{method}");
    }

    // The Secret Service keeps both, and everyone uses the first one found.
    let (state, probe) = recorded(Service::SecretService);
    let theirs = item(&state);
    let desktop = Desktop::new(GNOME);
    let options = upset(&[("CreateItem", Upset::Appear(theirs.clone()))]);
    let fake = desktop.fake(Service::SecretService, options, State::default());
    assert_eq!(desktop.karui(&["encrypt:probe"]), [&*probe]);
    let after = fake.state().entries;
    assert_eq!((after.len(), &after[0]), (2, &theirs));
}

/// Electron's item for the app, without the one it writes to test the keyring.
fn item(state: &State) -> Entry {
    state.entries.iter().find(|entry| entry.attributes.contains_key("application")).unwrap().clone()
}

#[test]
fn a_failed_write_leaves_no_entry_behind() {
    let kwallet = ["createFolder", "writePassword", "entryList", "renameEntry"];
    let mut cases = vec![(Service::SecretService, GNOME, "CreateItem", Upset::Fail)];
    for method in kwallet {
        cases.push((Service::KWallet, KDE, method, Upset::Fail));
        cases.push((Service::KWallet, KDE, method, Upset::SayNo));
    }
    for (service, env, method, how) in cases {
        let desktop = Desktop::new(env);
        let fake = desktop.fake(service, upset(&[(method, how.clone())]), State::default());
        assert_eq!(desktop.karui(&["encrypt:probe"]), [UNAVAILABLE], "{method} {how:?}");
        assert_eq!(fake.state().entries, [], "{method} {how:?}");
    }
}

/// KarUI gives its handle back whatever comes of the lookup, and other apps keep theirs.
#[test]
fn the_wallet_is_released_but_not_closed_for_others() {
    for old_kwallet in [false, true] {
        for upsets in [Vec::new(), vec![("readPassword".to_owned(), Upset::SayNo)]] {
            let desktop = Desktop::new(KDE);
            let options = Options { old_kwallet, upsets, ..Options::default() };
            let fake = desktop.fake(Service::KWallet, options, recorded(Service::KWallet).0);
            let theirs = fake.open_for("another-app");
            desktop.karui(&["encrypt:probe", "encrypt:probe"]);
            assert_eq!(fake.handles(), [(theirs, "another-app".to_owned())], "old: {old_kwallet}");
        }
    }
}

/// The keyring is unlocked between the search, which does not show it, and the check.
#[test]
fn an_item_hidden_while_the_keyring_was_locked_is_found() {
    let (state, probe) = recorded(Service::SecretService);
    let desktop = Desktop::new(GNOME);
    let options = Options { lock: Lock::Refuse, hide_locked: true, ..upset(&[("ReadAlias", Upset::Unlock)]) };
    let fake = desktop.fake(Service::SecretService, options, state.clone());
    assert_eq!(desktop.karui(&["encrypt:probe"]), [&*probe]);
    assert_untouched(&fake, &state);

    // Or by the user, at KarUI's prompt.
    let desktop = Desktop::new(GNOME);
    let options = Options { hide_locked: true, ..locked(Lock::Accept) };
    let fake = desktop.fake(Service::SecretService, options, state.clone());
    assert_eq!(desktop.karui(&["encrypt:probe"]), [&*probe]);
    assert_untouched(&fake, &state);
}

#[test]
fn an_item_may_be_in_another_collection() {
    let (mut state, probe) = recorded(Service::SecretService);
    state.entries.iter_mut().for_each(|entry| entry.folder = OTHER.into());
    let options = |other| Options { hide_locked: true, other: Some(other), ..Options::default() };

    let desktop = Desktop::new(GNOME);
    let fake = desktop.fake(Service::SecretService, options(Lock::Unlocked), state.clone());
    assert_eq!(desktop.karui(&["encrypt:probe"]), [&*probe]);
    assert_untouched(&fake, &state);

    // Locked, it may hold the item without showing it.
    let desktop = Desktop::new(GNOME);
    let fake = desktop.fake(Service::SecretService, options(Lock::Locked), state.clone());
    assert_eq!(desktop.karui(&["available", "encrypt:probe"]), ["false", UNAVAILABLE]);
    assert_untouched(&fake, &state);

    // Unlocked and without the item, it is no reason not to create one.
    let desktop = Desktop::new(GNOME);
    let fake = desktop.fake(Service::SecretService, options(Lock::Unlocked), State::default());
    assert!(desktop.karui(&["encrypt:probe"])[0].starts_with("763131"));
    assert_eq!(fake.state().entries.len(), 1);
}

/// It costs one call's wait, not one for every call of the app's.
#[test]
fn a_store_that_hangs_is_given_up_on_and_left_alone_for_a_while() {
    std::thread::scope(|scope| {
        for (service, env, method) in
            [(Service::KWallet, KDE, "hasEntry"), (Service::SecretService, GNOME, "SearchItems")]
        {
            scope.spawn(move || {
                let desktop = Desktop::new(env);
                let state = recorded(service).0;
                let fake = desktop.fake(service, upset(&[(method, Upset::Hang)]), state.clone());
                let start = Instant::now();
                let results = desktop.karui(&["available", "available", "encrypt:probe"]);
                assert_eq!(results, ["false", "false", UNAVAILABLE], "{service:?}");
                assert!(start.elapsed() < Duration::from_secs(40), "{service:?}: {:?}", start.elapsed());
                assert_untouched(&fake, &state);
            });
        }
    });
}

#[test]
fn a_service_that_goes_away_while_the_user_is_asked_is_unavailable() {
    for (service, env, method) in [(Service::KWallet, KDE, "open"), (Service::SecretService, GNOME, "Prompt")] {
        let desktop = Desktop::new(env);
        let (state, _) = recorded(service);
        let options = Options { lock: Lock::Accept, ..upset(&[(method, Upset::Vanish)]) };
        let fake = desktop.fake(service, options, state.clone());
        assert_eq!(desktop.karui(&["available", "encrypt:probe"]), ["false", UNAVAILABLE], "{service:?}");
        assert_untouched(&fake, &state);
    }
}

/// As Electron: it is only the desktop's choice, so asking never prompts.
#[test]
fn asking_for_the_backend_does_not_touch_the_store() {
    for (service, env) in BOTH {
        let desktop = Desktop::new(env);
        let fake = desktop.fake(service, locked(Lock::Accept), recorded(service).0);
        desktop.karui(&["backend"]);
        assert_eq!(fake.state().calls, Vec::<String>::new());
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
            // Unlocking KWallet is another app opening it.
            fake.open_for("another-app");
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
    let bad = BAD;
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
