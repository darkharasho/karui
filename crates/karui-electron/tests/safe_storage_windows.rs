//! `safeStorage` against `Local State` files, through `karui-electron-test`.
//!
//! Every process gets folders of its own, and the app has a name no real one has. What Electron
//! 44.8.0 does with the same files is in `docs/notes/safe-storage.md`. Nothing here prints a key.
#![cfg(windows)]

use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use serde_json::{json, Value};
use windows_sys::Win32::Foundation::LocalFree;
use windows_sys::Win32::Security::Cryptography::{
    CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
};

const TIMEOUT: Duration = Duration::from_secs(60);
const APP: &str = "karui-safe-storage-test";

const UNAVAILABLE: &str = "Error while encrypting the text provided to safeStorage.encryptString. Encryption is not available.";
const UNREADABLE: &str = "Error while decrypting the ciphertext provided to safeStorage.decryptString. Decryption is not available.";

const BAD: &str = "Error while decrypting the ciphertext provided to safeStorage.decryptString.";

/// Runs the steps in its arguments and prints each result; `reread` decrypts the value encrypted
/// last. `app.quit()`, unlike `app.exit()`,
/// lets Electron save `Local State`.
const SCRIPT: &str = r#"
const { app, safeStorage } = require('electron');
const fs = require('fs');
let last;
const steps = {
  available: () => safeStorage.isEncryptionAvailable(),
  encrypt: (text) => (last = safeStorage.encryptString(text)).toString('hex'),
  reread: () => JSON.stringify(safeStorage.decryptString(last)),
  decrypt: (hex) => JSON.stringify(safeStorage.decryptString(Buffer.from(hex, 'hex'))),
  wait: async (file) => { while (!fs.existsSync(file)) await new Promise((r) => setTimeout(r, 2)); return 'ok'; },
  hang: () => { for (;;); },
};
app.whenReady().then(async () => {
  for (const step of JSON.parse(process.env.STEPS)) {
    const [name, arg] = step.split(/:(.*)/s);
    let result;
    try { result = await steps[name](arg); } catch (err) { result = err.message; }
    fs.appendFileSync(process.env.OUT, result + '\n');
  }
  app.quit();
});
"#;

/// The app and its folders; all of it goes when dropped.
struct Desktop {
    dir: PathBuf,
}

impl Drop for Desktop {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Desktop {
    fn new() -> Desktop {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("karui-safe-storage-{}-{number}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for sub in ["app", "roaming", "local", "temp"] {
            std::fs::create_dir_all(dir.join(sub)).unwrap();
        }
        let package = json!({ "name": APP, "main": "main.js" }).to_string();
        std::fs::write(dir.join("app/package.json"), package).unwrap();
        std::fs::write(dir.join("app/main.js"), SCRIPT).unwrap();
        Desktop { dir }
    }

    fn with_local_state(text: impl AsRef<[u8]>) -> Desktop {
        let desktop = Desktop::new();
        std::fs::create_dir_all(desktop.user_data()).unwrap();
        std::fs::write(desktop.local_state(), text).unwrap();
        desktop
    }

    fn user_data(&self) -> PathBuf {
        self.dir.join("roaming").join(APP)
    }

    fn local_state(&self) -> PathBuf {
        self.user_data().join("Local State")
    }

    fn json(&self) -> Value {
        serde_json::from_slice(&std::fs::read(self.local_state()).unwrap()).unwrap()
    }

    /// The key in `Local State`, unprotected.
    fn key(&self) -> Vec<u8> {
        let protected = STANDARD.decode(self.json()["os_crypt"]["encrypted_key"].as_str().unwrap()).unwrap();
        dpapi(false, protected.strip_prefix(b"DPAPI").unwrap())
    }

    /// Starts the app; its results go to `<run>.txt`.
    fn start(&self, program: &Path, args: &[String], run: &str, steps: &[&str]) -> Child {
        Command::new(program)
            .arg(self.dir.join("app"))
            .args(args)
            .env("APPDATA", self.dir.join("roaming"))
            .env("LOCALAPPDATA", self.dir.join("local"))
            .env("TEMP", self.dir.join("temp"))
            .env("TMP", self.dir.join("temp"))
            .env("STEPS", serde_json::to_string(steps).unwrap())
            .env("OUT", self.out(run))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap()
    }

    fn start_karui(&self, run: &str, steps: &[&str]) -> Child {
        self.start(Path::new(env!("CARGO_BIN_EXE_karui-electron-test")), &[], run, steps)
    }

    fn out(&self, run: &str) -> PathBuf {
        self.dir.join(format!("{run}.txt"))
    }

    /// The results so far, one per step.
    fn results(&self, run: &str) -> Vec<String> {
        let out = std::fs::read_to_string(self.out(run)).unwrap_or_default();
        out.lines().map(str::to_owned).collect()
    }

    /// Waits for the app to end, or kills it when it takes too long.
    fn finish(&self, mut child: Child, run: &str, steps: usize) -> Vec<String> {
        let deadline = Instant::now() + TIMEOUT;
        while child.try_wait().unwrap().is_none() {
            if Instant::now() > deadline {
                let _ = child.kill();
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let (status, results) = (child.wait().unwrap(), self.results(run));
        assert!(status.success(), "{status}: {results:?}");
        assert_eq!(results.len(), steps, "{results:?}");
        results
    }

    fn karui(&self, steps: &[&str]) -> Vec<String> {
        let _ = std::fs::remove_file(self.out("karui"));
        self.finish(self.start_karui("karui", steps), "karui", steps.len())
    }

    /// The same app and `Local State` in Electron, which does not take its folders from `APPDATA`.
    fn electron(&self, electron: &Path, steps: &[&str]) -> Vec<String> {
        let _ = std::fs::remove_file(self.out("electron"));
        let args = [format!("--user-data-dir={}", self.user_data().display()), "--disable-gpu".into()];
        self.finish(self.start(electron, &args, "electron", steps), "electron", steps.len())
    }

    /// Nothing is left beside `Local State`.
    fn assert_no_leftovers(&self) {
        let names = std::fs::read_dir(self.user_data()).unwrap().map(|entry| entry.unwrap().file_name());
        let extra: Vec<_> = names.filter(|name| name.to_string_lossy().starts_with("Local State.")).collect();
        assert!(extra.is_empty(), "{extra:?}");
    }
}

/// Set `KARUI_ELECTRON` to an Electron 44.8.0 binary to run the tests against it.
fn real_electron() -> Option<PathBuf> {
    let electron = std::env::var_os("KARUI_ELECTRON").map(PathBuf::from);
    if electron.is_none() {
        println!("SKIPPED: KARUI_ELECTRON is not set");
    }
    electron
}

fn dpapi(protect: bool, data: &[u8]) -> Vec<u8> {
    use std::ptr::{null, null_mut};
    let input = CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr().cast_mut() };
    let mut output = CRYPT_INTEGER_BLOB::default();
    let flags = CRYPTPROTECT_UI_FORBIDDEN;
    // SAFETY: `input` is only read; `output` is ours to free once the call succeeds.
    unsafe {
        let done = if protect {
            CryptProtectData(&input, null(), null(), null(), null(), flags, &mut output)
        } else {
            CryptUnprotectData(&input, null_mut(), null(), null(), null(), flags, &mut output)
        };
        assert_ne!(done, 0, "DPAPI: {}", std::io::Error::last_os_error());
        let bytes = std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
        LocalFree(output.pbData.cast());
        bytes
    }
}

/// `encrypted_key` for `key`, as Electron would write it.
fn encrypted_key(key: &[u8]) -> String {
    STANDARD.encode([&b"DPAPI"[..], &dpapi(true, key)].concat())
}

fn local_state(encrypted_key: impl Into<Value>) -> String {
    json!({ "os_crypt": { "encrypted_key": encrypted_key.into() } }).to_string()
}

#[test]
fn a_key_made_by_electron_decrypts_its_value() {
    let Some(electron) = real_electron() else { return };
    let desktop = Desktop::new();
    let values = desktop.electron(&electron, &["encrypt:probe", "encrypt:"]);
    let before = std::fs::read(desktop.local_state()).unwrap();
    let (probe, empty) = (format!("decrypt:{}", values[0]), format!("decrypt:{}", values[1]));
    assert_eq!(desktop.karui(&["available", &probe, &empty])[..], ["true", "\"probe\"", "\"\""]);
    assert!(desktop.karui(&["encrypt:probe"])[0].starts_with("763130"));
    assert!(std::fs::read(desktop.local_state()).unwrap() == before);
}

#[test]
fn electron_reads_what_karui_wrote() {
    let Some(electron) = real_electron() else { return };
    let desktop = Desktop::with_local_state(local_state(encrypted_key(&[7; 32])));
    let ours = desktop.karui(&["encrypt:probe", "encrypt:"]);
    let (probe, empty) = (format!("decrypt:{}", ours[0]), format!("decrypt:{}", ours[1]));
    assert_eq!(desktop.electron(&electron, &[&probe, &empty]), ["\"probe\"", "\"\""]);
    assert!(desktop.key() == [7; 32]);
}

#[test]
fn a_missing_local_state_gets_a_key_electron_accepts() {
    let desktop = Desktop::new();
    // Asking is not enough to create it.
    assert_eq!(desktop.karui(&["available", "decrypt:"]), ["true", "\"\""]);
    assert!(!desktop.local_state().exists());

    let ours = desktop.karui(&["encrypt:probe", "available"]);
    assert!(ours[0].starts_with("763130"), "{ours:?}");
    let key = desktop.key();
    assert_eq!(key.len(), 32);
    desktop.assert_no_leftovers();
    // And the next run reads it.
    let decrypt = format!("decrypt:{}", ours[0]);
    assert_eq!(desktop.karui(&[&decrypt]), ["\"probe\""]);

    let Some(electron) = real_electron() else { return };
    let theirs = desktop.electron(&electron, &[&decrypt, "encrypt:probe"]);
    assert_eq!(theirs[0], "\"probe\"");
    // Electron protects the key anew, but it is the same one.
    assert!(desktop.key() == key);
    assert_eq!(desktop.karui(&[&format!("decrypt:{}", theirs[1])]), ["\"probe\""]);
}

#[test]
fn other_fields_in_local_state_survive() {
    // Numbers a parser would round, and a key that belongs to another part of Chromium.
    let text = r#"{"a":{"b":1},"big":123456789012345678901234567890,"os_crypt":{"app_bound_encrypted_key":"QVBQQg==","audit_enabled":true},"real":1.10}"#;
    let desktop = Desktop::with_local_state(text);
    let ours = desktop.karui(&["encrypt:probe"]).remove(0);
    let after = std::fs::read_to_string(desktop.local_state()).unwrap();
    let encrypted_key = desktop.json()["os_crypt"]["encrypted_key"].as_str().unwrap().to_owned();
    assert!(after.replace(&format!(r#","encrypted_key":"{encrypted_key}""#), "") == text);
    desktop.assert_no_leftovers();
    assert_eq!(desktop.karui(&[&format!("decrypt:{ours}")]), ["\"probe\""]);
}

#[test]
fn an_unreadable_local_state_or_key_is_unavailable_and_left_alone() {
    let mut damaged = STANDARD.decode(encrypted_key(&[7; 32])).unwrap();
    let last = damaged.len() - 20;
    damaged[last] ^= 1;
    let unprefixed = STANDARD.encode(dpapi(true, &[7; 32]));
    for (what, text) in [
        ("damaged key", local_state(STANDARD.encode(damaged))),
        ("no prefix", local_state(unprefixed)),
        ("short key", local_state(encrypted_key(&[7; 16]))),
        ("not base64", local_state("%%%")),
        ("empty key", local_state("")),
        ("a number", local_state(5)),
        ("null", local_state(Value::Null)),
        ("os_crypt is not an object", r#"{"os_crypt":5}"#.into()),
        ("not an object", "[1]".into()),
        ("cut off", r#"{"a":"#.into()),
        ("zeros", "\0\0\0\0".into()),
        ("only a byte order mark", "\u{feff}".into()),
    ] {
        let desktop = Desktop::with_local_state(&text);
        let results = desktop.karui(&["available", "encrypt:probe", "decrypt:", "decrypt:763130"]);
        assert_eq!(results, ["false", UNAVAILABLE, UNREADABLE, UNREADABLE], "{what}");
        assert!(std::fs::read_to_string(desktop.local_state()).unwrap() == text, "{what}");
        desktop.assert_no_leftovers();
    }
}

/// A power cut can leave the file without its text. No key is lost with it that wasn't already.
#[test]
fn an_empty_local_state_gets_a_key_as_a_missing_one_does() {
    for text in ["", " \r\n\t\n"] {
        let desktop = Desktop::with_local_state(text);
        // Asking is not enough to change it.
        assert_eq!(desktop.karui(&["available", "decrypt:"]), ["true", "\"\""], "{text:?}");
        assert_eq!(std::fs::read_to_string(desktop.local_state()).unwrap(), text);
        let ours = desktop.karui(&["encrypt:probe"]).remove(0);
        assert!(ours.starts_with("763130"), "{text:?}: {ours}");
        assert_eq!(desktop.key().len(), 32);
        desktop.assert_no_leftovers();
        assert_eq!(desktop.karui(&[&format!("decrypt:{ours}")]), ["\"probe\""], "{text:?}");
    }
}

#[test]
fn a_local_state_that_cannot_be_opened_is_left_alone_and_used_later() {
    let text = local_state(encrypted_key(&[7; 32]));
    let desktop = Desktop::with_local_state(&text);
    let free = desktop.dir.join("free");
    let held = std::fs::OpenOptions::new().read(true).share_mode(0).open(desktop.local_state()).unwrap();
    let steps = ["available", "encrypt:probe", &format!("wait:{}", free.display()), "available", "encrypt:probe"];
    let child = desktop.start_karui("karui", &steps);
    let deadline = Instant::now() + TIMEOUT;
    while desktop.results("karui").len() < 2 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(5));
    }
    drop(held);
    std::fs::write(&free, "").unwrap();
    let results = desktop.finish(child, "karui", steps.len());
    assert_eq!(results[..4], ["false", UNAVAILABLE, "ok", "true"]);
    assert!(results[4].starts_with("763130"));
    assert!(std::fs::read_to_string(desktop.local_state()).unwrap() == text);
}

/// Nothing is encrypted with a key that could not be saved.
#[test]
fn a_local_state_that_cannot_be_replaced_is_left_alone() {
    let desktop = Desktop::with_local_state("{}");
    let held = std::fs::OpenOptions::new().read(true).share_mode(1).open(desktop.local_state()).unwrap();
    assert_eq!(desktop.karui(&["encrypt:probe"]), [UNAVAILABLE]);
    drop(held);
    assert_eq!(std::fs::read_to_string(desktop.local_state()).unwrap(), "{}");
    desktop.assert_no_leftovers();
}

/// The key is on the disk before the value is handed out: Electron, which saves it later, loses it.
#[test]
fn a_value_survives_the_app_being_killed_right_after() {
    let desktop = Desktop::new();
    let mut child = desktop.start_karui("killed", &["encrypt:probe", "hang"]);
    let deadline = Instant::now() + TIMEOUT;
    let value = loop {
        // Not until the line is whole.
        let out = std::fs::read_to_string(desktop.out("killed")).unwrap_or_default();
        if let Some((value, _)) = out.split_once('\n') {
            break value.to_owned();
        }
        assert!(Instant::now() < deadline);
    };
    child.kill().unwrap();
    child.wait().unwrap();
    assert_eq!(desktop.karui(&[&format!("decrypt:{value}")]), ["\"probe\""]);
}

#[test]
fn first_runs_at_the_same_time_agree_on_one_key() {
    let desktop = Desktop::new();
    let go = desktop.dir.join("go");
    let wait = format!("wait:{}", go.display());
    let runs: Vec<String> = (0..6).map(|n| format!("run{n}")).collect();
    let children: Vec<Child> = runs.iter().map(|run| desktop.start_karui(run, &[&wait, "encrypt:probe"])).collect();
    std::thread::sleep(Duration::from_secs(1));
    std::fs::write(&go, "").unwrap();
    let values: Vec<String> =
        runs.iter().zip(children).map(|(run, child)| desktop.finish(child, run, 2).remove(1)).collect();
    for value in values {
        assert_eq!(desktop.karui(&[&format!("decrypt:{value}")]), ["\"probe\""]);
    }
    desktop.assert_no_leftovers();
}

/// The key an old value needs is gone for good, and Windows has no doubt about it. New values
/// still work, in this run and the next.
#[test]
fn after_the_key_is_removed_new_secrets_can_be_stored() {
    let old = Desktop::with_local_state(local_state(encrypted_key(&[7; 32])));
    let old = old.karui(&["encrypt:probe", "encrypt:text"]);
    // Of 4 bytes, `text` makes a value whose length would also suit AES-CBC.
    let (probe, text) = (format!("decrypt:{}", old[0]), format!("decrypt:{}", old[1]));
    for desktop in [Desktop::new(), Desktop::with_local_state(r#"{"a":1}"#)] {
        let results = desktop.karui(&[&probe, &text, "available", "encrypt:probe", "reread", &probe]);
        assert_eq!(results[..3], [BAD, BAD, "true"]);
        assert!(results[3].starts_with("763130"));
        assert_eq!(results[4..], ["\"probe\"", BAD]);
        let next = desktop.karui(&[&probe, "available", &format!("decrypt:{}", results[3])]);
        assert_eq!(next, [BAD, "true", "\"probe\""]);
    }
}

/// Electron 44.8.0's answers, but for `v10` alone, which crashes it.
#[test]
fn odd_values_get_electrons_answers() {
    let desktop = Desktop::with_local_state(local_state(encrypted_key(&[7; 32])));
    let bad = BAD;
    let unprefixed = format!("{bad} Ciphertext does not appear to be encrypted.");
    let wrong = format!("decrypt:763130{}", "00".repeat(40));
    let steps = ["decrypt:", "decrypt:763130", "decrypt:763131", "decrypt:78", "decrypt:706c61696e2074657874", &wrong];
    assert_eq!(desktop.karui(&steps), ["\"\"", bad, bad, &unprefixed, &unprefixed, bad]);
}
