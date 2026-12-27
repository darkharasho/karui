//! The key behind Windows' `v10` values: 32 bytes, protected with DPAPI, in the `Local State` file
//! of the app's `userData` folder (`docs/notes/safe-storage.md`).
//!
//! Electron keeps other things in that file and rewrites all of it, perhaps while KarUI looks. And
//! what a replaced key encrypted is lost for good. So a key is added only to a file that is not
//! there or that clearly has none, and any other file is left exactly as it is.

use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Write};
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::ptr;
use std::sync::Once;
use std::time::Duration;

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use serde_json::value::RawValue;
use windows_sys::Win32::Foundation::{LocalFree, ERROR_ALREADY_EXISTS, ERROR_FILE_EXISTS};
use windows_sys::Win32::Security::Cryptography::{
    CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
};
use windows_sys::Win32::Storage::FileSystem::{
    MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH,
};

use super::{Key, KeyState};

/// What `encrypted_key` starts with, before DPAPI's own bytes.
const PREFIX: &[u8] = b"DPAPI";

/// How often to look again when another program changes the file meanwhile.
const TRIES: usize = 5;

pub(super) fn find_key(user_data: &Path, create: bool) -> KeyState {
    match key(user_data, create) {
        Ok(Some(key)) => KeyState::Ready(Key::Windows(key)),
        Ok(None) => KeyState::Missing,
        Err(Unusable(why)) => {
            static LOGGED: Once = Once::new();
            LOGGED.call_once(|| eprintln!("safeStorage: Local State is not usable: {why}"));
            KeyState::Unavailable
        }
    }
}

/// Why there is no key to use. It goes to the log, so it never quotes the file or its path.
#[derive(Debug)]
struct Unusable(String);

fn unusable<T>(why: &str) -> Result<T, Unusable> {
    Err(Unusable(why.to_owned()))
}

/// The key in the file, or `None` when the file clearly has none.
fn key(user_data: &Path, create: bool) -> Result<Option<[u8; 32]>, Unusable> {
    if !user_data.is_absolute() {
        return unusable("userData is not an absolute path");
    }
    let file = user_data.join("Local State");
    // A new key is used only once it is read back from the file, whoever put it there.
    for _ in 0..TRIES {
        let before = read(&file)?;
        let fields = fields(before.as_deref())?;
        if let Some(key) = fields.os_crypt.get("encrypted_key") {
            return unprotect_key(key).map(Some);
        }
        if !create {
            return Ok(None);
        }
        put_in_place(&file, before.as_deref(), &fields.with_new_key()?)?;
    }
    unusable("it did not keep the new key")
}

/// How often to look before the file counts as missing, 10 ms apart. Electron replaces it with
/// `ReplaceFile`, during which it is gone: for up to 17 ms, measured on a busy machine.
const LOOKS: usize = 6;

/// The file's bytes, or `None` when it is not there.
fn read(file: &Path) -> Result<Option<Vec<u8>>, Unusable> {
    for look in 0..LOOKS {
        if look > 0 {
            std::thread::sleep(Duration::from_millis(10));
        }
        match fs::read(file) {
            Ok(bytes) => return Ok(Some(bytes)),
            Err(err) if err.kind() == ErrorKind::NotFound => {}
            Err(err) => return Err(failed("reading it", &err)),
        }
    }
    Ok(None)
}

/// `err` without its text, which may hold a path.
fn failed(what: &str, err: &std::io::Error) -> Unusable {
    Unusable(match err.raw_os_error() {
        Some(code) => format!("{what}: error {code}"),
        None => format!("{what}: {}", err.kind()),
    })
}

/// A JSON object whose values keep the text they had in the file.
type Fields = BTreeMap<String, Box<RawValue>>;

struct LocalState {
    all: Fields,
    os_crypt: Fields,
}

fn fields(file: Option<&[u8]>) -> Result<LocalState, Unusable> {
    let object = |json: &[u8]| {
        serde_json::from_slice::<Fields>(json).map_err(|_| Unusable("it is not in the expected form".into()))
    };
    let all = file.map(object).transpose()?.unwrap_or_default();
    let os_crypt = all.get("os_crypt").map(|json| object(json.get().as_bytes()));
    Ok(LocalState { os_crypt: os_crypt.transpose()?.unwrap_or_default(), all })
}

impl LocalState {
    /// The file's new text: everything it had, and a new key.
    fn with_new_key(mut self) -> Result<Vec<u8>, Unusable> {
        fn json(value: &impl serde::Serialize) -> Result<Box<RawValue>, Unusable> {
            serde_json::value::to_raw_value(value).map_err(|_| Unusable("no JSON for the new key".into()))
        }
        let mut key = [0; 32];
        getrandom::fill(&mut key).map_err(|_| Unusable("no random numbers".into()))?;
        let protected = STANDARD.encode([PREFIX, &dpapi(Dpapi::Protect, &key)?].concat());
        self.os_crypt.insert("encrypted_key".into(), json(&protected)?);
        self.all.insert("os_crypt".into(), json(&self.os_crypt)?);
        Ok(json(&self.all)?.get().as_bytes().to_vec())
    }
}

/// Makes `text` the file's, unless the file is no longer what it was `before`. The caller reads
/// whichever it is.
///
/// A file that was not there is never replaced: Windows refuses the move. One that was could still
/// be changed between the last look and the move, for which Windows has no safe call.
fn put_in_place(file: &Path, before: Option<&[u8]>, text: &[u8]) -> Result<(), Unusable> {
    let mut suffix = [0; 8];
    getrandom::fill(&mut suffix).map_err(|_| Unusable("no random numbers".into()))?;
    let temporary = file.with_file_name(format!("Local State.karui-{:016x}.tmp", u64::from_ne_bytes(suffix)));
    let written = write(&temporary, text).and_then(|()| {
        if read(file)?.as_deref() != before {
            return Ok(());
        }
        rename(&temporary, file, before.is_some())
    });
    // Already gone when it was moved.
    let _ = fs::remove_file(&temporary);
    written
}

/// Writes a new file, and waits until it is on the disk.
fn write(file: &Path, text: &[u8]) -> Result<(), Unusable> {
    let write = || {
        fs::create_dir_all(file.parent().expect("it is in userData"))?;
        let mut file = OpenOptions::new().write(true).create_new(true).open(file)?;
        file.write_all(text)?;
        file.sync_all()
    };
    write().map_err(|err| failed("writing beside it", &err))
}

fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain([0]).collect()
}

/// A file that turns up at `to` while `replace` is false is kept, and is no error.
fn rename(from: &Path, to: &Path, replace: bool) -> Result<(), Unusable> {
    let (from, to) = (wide(from), wide(to));
    let flags = MOVEFILE_WRITE_THROUGH | if replace { MOVEFILE_REPLACE_EXISTING } else { 0 };
    // SAFETY: both are NUL-terminated and outlive the call.
    if unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), flags) } != 0 {
        return Ok(());
    }
    let err = std::io::Error::last_os_error();
    match err.raw_os_error().map(|code| code as u32) {
        Some(ERROR_ALREADY_EXISTS | ERROR_FILE_EXISTS) if !replace => Ok(()),
        _ => Err(failed("replacing it", &err)),
    }
}

fn unprotect_key(json: &RawValue) -> Result<[u8; 32], Unusable> {
    let encoded: String =
        serde_json::from_str(json.get()).map_err(|_| Unusable("its key is not text".into()))?;
    let bytes = STANDARD.decode(encoded).map_err(|_| Unusable("its key is not base64".into()))?;
    let Some(protected) = bytes.strip_prefix(PREFIX) else {
        return unusable("its key is not protected with DPAPI");
    };
    let key = dpapi(Dpapi::Unprotect, protected)?;
    key.try_into().map_err(|_| Unusable("its key has the wrong length".into()))
}

#[derive(Clone, Copy)]
enum Dpapi {
    Protect,
    Unprotect,
}

/// `data` protected for this Windows user, or the reverse. Never asks the user anything.
fn dpapi(how: Dpapi, data: &[u8]) -> Result<Vec<u8>, Unusable> {
    let len = data.len().try_into().map_err(|_| Unusable("its key is too long".into()))?;
    let input = CRYPT_INTEGER_BLOB { cbData: len, pbData: data.as_ptr().cast_mut() };
    let mut output = CRYPT_INTEGER_BLOB::default();
    let (none, flags) = (ptr::null(), CRYPTPROTECT_UI_FORBIDDEN);
    // SAFETY: `input` is only read, and lives through the call; the optional arguments are null.
    // On success `output` is a buffer of `cbData` bytes that is ours to free.
    unsafe {
        let done = match how {
            Dpapi::Protect => {
                CryptProtectData(&input, ptr::null(), none, ptr::null(), ptr::null(), flags, &mut output)
            }
            Dpapi::Unprotect => {
                CryptUnprotectData(&input, ptr::null_mut(), none, ptr::null(), ptr::null(), flags, &mut output)
            }
        };
        if done == 0 {
            return Err(failed("DPAPI", &std::io::Error::last_os_error()));
        }
        let bytes = std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
        LocalFree(output.pbData.cast());
        Ok(bytes)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};

    use windows_sys::Win32::Storage::FileSystem::ReplaceFileW;

    use super::*;

    /// A folder of the test's own, empty.
    fn folder(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("karui-local-state-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// As Electron replaces it. It may be impossible to open meanwhile, but it is never "missing".
    #[test]
    fn a_file_that_is_being_replaced_is_not_missing() {
        let dir = folder("replaced");
        let (file, new) = (dir.join("Local State"), dir.join("new"));
        fs::write(&file, "{}").unwrap();
        let done = AtomicBool::new(false);
        let missing = std::thread::scope(|scope| {
            scope.spawn(|| {
                while !done.load(Ordering::Relaxed) {
                    fs::write(&new, "{}").unwrap();
                    // SAFETY: both names are NUL-terminated and outlive the call.
                    unsafe {
                        let (to, from) = (wide(&file), wide(&new));
                        ReplaceFileW(to.as_ptr(), from.as_ptr(), ptr::null(), 0, ptr::null(), ptr::null());
                    }
                }
            });
            let start = std::time::Instant::now();
            let mut missing = 0;
            while start.elapsed() < Duration::from_secs(1) {
                missing += usize::from(matches!(read(&file), Ok(None)));
            }
            done.store(true, Ordering::Relaxed);
            missing
        });
        assert_eq!(missing, 0);
        fs::remove_dir_all(&dir).unwrap();
    }

    /// What Electron writes between KarUI's look and its own write is kept, and nothing is left over.
    #[test]
    fn a_file_that_changed_meanwhile_is_kept() {
        let dir = folder("changed");
        let file = dir.join("Local State");
        fs::write(&file, "theirs").unwrap();
        for before in [None, Some(&b"older"[..])] {
            put_in_place(&file, before, b"ours").unwrap();
            assert_eq!(fs::read(&file).unwrap(), b"theirs");
        }
        // Even if it turns up after the last look.
        let temporary = dir.join("temporary");
        fs::write(&temporary, "ours").unwrap();
        rename(&temporary, &file, false).unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"theirs");
        fs::remove_file(&temporary).unwrap();

        put_in_place(&file, Some(b"theirs"), b"ours").unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"ours");
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        fs::remove_dir_all(&dir).unwrap();
    }
}
