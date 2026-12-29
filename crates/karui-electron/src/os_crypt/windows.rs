//! The key behind Windows' `v10` values: 32 bytes, protected with DPAPI, in the `Local State` file
//! of the app's `userData` folder (`docs/notes/safe-storage.md`).
//!
//! Electron keeps other things in that file and rewrites all of it, perhaps while KarUI looks. And
//! what a replaced key encrypted is lost for good. So a key is added only to a file that is not
//! there, that is empty, as after a power cut, or that clearly has none. Any other file is left
//! exactly as it is.

use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::ptr;
use std::sync::Once;
use std::time::Duration;

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use serde_json::value::RawValue;
use windows_sys::Win32::Foundation::{
    LocalFree, ERROR_ALREADY_EXISTS, ERROR_FILE_EXISTS, ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND,
};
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

/// The file's bytes, or `None` when it is certainly not there.
fn read(file: &Path) -> Result<Option<Vec<u8>>, Unusable> {
    read_with(file, || match fs::read(file) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(err) if is_missing(&err) => Ok(None),
        Err(err) => Err(failed("reading it", &err)),
    })
}

/// `look` reads the file once.
fn read_with(
    file: &Path,
    mut look: impl FnMut() -> Result<Option<Vec<u8>>, Unusable>,
) -> Result<Option<Vec<u8>>, Unusable> {
    if let Some(found) = look_repeatedly(&mut look)? {
        return Ok(Some(found));
    }
    let missing = check_missing(file);
    // It may have turned up since the last look, for which `check_missing` has no good answer.
    match look()? {
        Some(found) => Ok(Some(found)),
        None => missing.map(|()| None),
    }
}

/// Looks until there is something, an error, or no more [`LOOKS`].
fn look_repeatedly<T>(mut look: impl FnMut() -> Result<Option<T>, Unusable>) -> Result<Option<T>, Unusable> {
    for _ in 1..LOOKS {
        if let Some(found) = look()? {
            return Ok(Some(found));
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    look()
}

/// Whether Windows says that a file or folder is missing. `ErrorKind::NotFound` will not do: it is
/// also a drive or a network share that cannot be reached.
fn is_missing(err: &io::Error) -> bool {
    matches!(err.raw_os_error().map(|code| code as u32), Some(ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND))
}

/// An error unless the nearest folder above `file` that is there can be read. Windows also calls a
/// path missing when its drive is, or what a link in it leads to.
fn check_missing(file: &Path) -> Result<(), Unusable> {
    for path in file.ancestors() {
        // The link itself, not what it leads to.
        match fs::symlink_metadata(path) {
            Ok(_) => return fs::read_dir(path).map(drop).map_err(|err| failed("reaching it", &err)),
            Err(err) if is_missing(&err) => {}
            Err(err) => return Err(failed("reaching it", &err)),
        }
    }
    unusable("its drive is missing")
}

/// `err` without its text, which may hold a path.
fn failed(what: &str, err: &io::Error) -> Unusable {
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
    let text = file.filter(|text| !text.trim_ascii().is_empty());
    let all = text.map(object).transpose()?.unwrap_or_default();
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

/// `path` for a Windows call, NUL-terminated. In the `\\?\` form, as `std::fs` uses for long paths:
/// the others end at 260 characters.
fn wide(path: &Path) -> io::Result<Vec<u16>> {
    let path: Vec<u16> = std::path::absolute(path)?.as_os_str().encode_wide().collect();
    let utf16 = |text: &str| text.encode_utf16().collect::<Vec<u16>>();
    let (prefix, rest) = if path.starts_with(&utf16(r"\\?\")) || path.starts_with(&utf16(r"\\.\")) {
        ("", &path[..])
    } else if let Some(share) = path.strip_prefix(&utf16(r"\\")[..]) {
        (r"\\?\UNC\", share)
    } else {
        (r"\\?\", &path[..])
    };
    Ok([&utf16(prefix), rest, &[0]].concat())
}

/// A file that turns up at `to` while `replace` is false is kept, and is no error.
fn rename(from: &Path, to: &Path, replace: bool) -> Result<(), Unusable> {
    let wide = |path| wide(path).map_err(|err| failed("naming it", &err));
    let (from, to) = (wide(from)?, wide(to)?);
    let flags = MOVEFILE_WRITE_THROUGH | if replace { MOVEFILE_REPLACE_EXISTING } else { 0 };
    // SAFETY: both are NUL-terminated and outlive the call.
    if unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), flags) } != 0 {
        return Ok(());
    }
    let err = io::Error::last_os_error();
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
            return Err(failed("DPAPI", &io::Error::last_os_error()));
        }
        let bytes = std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
        LocalFree(output.pbData.cast());
        Ok(bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder of the test's own, empty.
    fn folder(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("karui-local-state-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn only_a_missing_file_or_folder_is_missing() {
        for code in [2, 3] {
            assert!(is_missing(&io::Error::from_raw_os_error(code)), "{code}");
        }
        // Access denied, no such drive, not ready, sharing violation, no such server, connection
        // lost, no such share, bad name, network unreachable, and one that is not from Windows.
        for code in [5, 15, 21, 32, 53, 64, 67, 123, 1231] {
            assert!(!is_missing(&io::Error::from_raw_os_error(code)), "{code}");
        }
        assert!(!is_missing(&io::ErrorKind::NotFound.into()));
    }

    /// `userData` on a drive or share that is away, or behind a link to one, may well have a key.
    #[test]
    fn a_local_state_out_of_reach_is_not_missing() {
        let drive = (b'D'..=b'Z')
            .map(|letter| format!(r"{}:\", letter as char))
            .find(|drive| fs::symlink_metadata(drive).is_err_and(|err| is_missing(&err)))
            .expect("a drive letter not in use");
        let share = Path::new(r"\\localhost\karui-no-such-share\app");

        let dir = folder("link");
        let (target, link) = (dir.join("target"), dir.join("link"));
        fs::create_dir(&target).unwrap();
        let linked = std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(&link).arg(&target).output();
        assert!(linked.unwrap().status.success());
        // With its target there, the link is a folder like any other.
        assert!(matches!(key(&link, false), Ok(None)));
        fs::remove_dir(&target).unwrap();

        for user_data in [&Path::new(&drive).join("app"), share, &link, &link.join("app")] {
            assert!(key(user_data, false).is_err(), "{}", user_data.display());
            assert!(key(user_data, true).is_err(), "{}", user_data.display());
        }
        fs::remove_dir(&link).unwrap();
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);

        // A first run: neither the app's folder nor the one above it is there yet.
        assert!(matches!(key(&dir.join("company").join("app"), false), Ok(None)));
        fs::remove_dir_all(&dir).unwrap();
    }

    /// While Electron replaces the file, it is gone for a moment.
    #[test]
    fn a_file_that_comes_back_is_not_missing() {
        for (gone, found) in [(0, Some(())), (LOOKS - 1, Some(())), (LOOKS, None)] {
            let mut looks = 0;
            let look = || {
                looks += 1;
                Ok((looks > gone).then_some(()))
            };
            assert_eq!(look_repeatedly(look).unwrap(), found, "{gone}");
            assert_eq!(looks, LOOKS.min(gone + 1));
        }
    }

    /// Another first run can write the file after the last look.
    #[test]
    fn a_file_that_turns_up_after_the_last_look_is_read() {
        let dir = folder("late");
        let file = dir.join("Local State");
        let mut looks = 0;
        let found = read_with(&file, || {
            let found = fs::read(&file).ok();
            looks += 1;
            if looks == LOOKS {
                fs::write(&file, "theirs").unwrap();
            }
            Ok(found)
        });
        assert_eq!(found.unwrap().as_deref(), Some(&b"theirs"[..]));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn paths_get_the_form_without_a_length_limit() {
        for (path, extended) in [
            (r"C:\a\Local State", r"\\?\C:\a\Local State"),
            ("C:/a/b", r"\\?\C:\a\b"),
            (r"\\server\share\a", r"\\?\UNC\server\share\a"),
            (r"\\?\C:\a", r"\\?\C:\a"),
        ] {
            let expected: Vec<u16> = extended.encode_utf16().chain([0]).collect();
            assert_eq!(wide(Path::new(path)).unwrap(), expected, "{path}");
        }
    }

    #[test]
    fn a_long_path_gets_a_key_too() {
        let dir = folder("long");
        let user_data = dir.join("a".repeat(120)).join("b".repeat(120));
        assert!(user_data.as_os_str().len() > 240);
        let made = key(&user_data, true).unwrap();
        assert!(made.is_some() && key(&user_data, false).unwrap() == made);
        // And to a file that is there.
        fs::write(user_data.join("Local State"), "{}").unwrap();
        assert!(key(&user_data, true).unwrap().is_some());
        assert_eq!(fs::read_dir(&user_data).unwrap().count(), 1);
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
