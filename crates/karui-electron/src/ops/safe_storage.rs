//! `safeStorage`: values encrypted with a key from the system's store. The key is looked up on
//! first use, since that may ask the user to unlock the store.

use std::path::Path;

use karui_js::{OpError, OpRegistry, OpState, OpValue};

use crate::os_crypt::{self, CryptError, Found, Key, KeyState, Lookup};

pub(crate) fn register(registry: &mut OpRegistry) {
    registry.sync("safeStorageBackend", backend);
    registry.sync("safeStorageStatus", status);
    registry.sync("safeStorageEncrypt", encrypt);
    registry.sync("safeStorageDecrypt", decrypt);
}

/// The key once found, kept in the op state. Anything else is looked up again: the store may
/// have been unlocked since.
struct Storage {
    backend: &'static str,
    key: Key,
}

/// What came of asking for proof that there is no key, once in a run: when a value needed the key
/// that the store did not show. An app that is told "available" may take such a value for lost and
/// delete it.
enum Absence {
    Proven,
    /// Until a lookup finds the key, encryption counts as unavailable and no key is created.
    Unproven,
}

fn text(args: &[OpValue], i: usize) -> &str {
    match args.get(i) {
        Some(OpValue::String(s)) => s,
        _ => "",
    }
}

/// The key; `args[first]` and the next are the app's name and its `userData` folder, which only
/// JS knows (the app can change them).
fn find(state: &mut OpState, args: &[OpValue], first: usize, lookup: Lookup) -> Found {
    if let Some(Storage { backend, key }) = state.extra::<Storage>() {
        return Found { backend, state: KeyState::Ready(key.clone()) };
    }
    let unproven = matches!(state.extra::<Absence>(), Some(Absence::Unproven));
    let lookup = if unproven { Lookup::Look } else { lookup };
    let user_data = Path::new(text(args, first + 1));
    let mut found = os_crypt::find_key(text(args, first), user_data, lookup);
    match &found.state {
        KeyState::Ready(key) => {
            state.put_extra(Storage { backend: found.backend, key: key.clone() });
        }
        KeyState::Missing if unproven => found.state = KeyState::Unavailable,
        KeyState::Missing | KeyState::Unavailable => {}
    }
    found
}

fn unavailable() -> OpError {
    OpError::with_code("ERR_KARUI_NO_KEY", "the key store is not available")
}

/// `safeStorageBackend()`: the store's name. Never looks anything up.
fn backend(_: &mut OpState, _: Vec<OpValue>) -> Result<OpValue, OpError> {
    Ok(OpValue::String(os_crypt::backend().into()))
}

/// `safeStorageStatus(name, userData)`: `{ available, backend }`. A store with no key yet is
/// available: `safeStorageEncrypt` will create it.
fn status(state: &mut OpState, args: Vec<OpValue>) -> Result<OpValue, OpError> {
    let found = find(state, &args, 0, Lookup::Look);
    let available = !matches!(found.state, KeyState::Unavailable);
    Ok(OpValue::Object(vec![
        ("available".into(), OpValue::Bool(available)),
        ("backend".into(), OpValue::String(found.backend.into())),
    ]))
}

/// `safeStorageEncrypt(text, name, userData)`: the encrypted bytes.
fn encrypt(state: &mut OpState, args: Vec<OpValue>) -> Result<OpValue, OpError> {
    match find(state, &args, 1, Lookup::Create).state {
        KeyState::Ready(key) => Ok(OpValue::Bytes(os_crypt::encrypt(&key, text(&args, 0)))),
        KeyState::Missing | KeyState::Unavailable => Err(unavailable()),
    }
}

/// `safeStorageDecrypt(bytes, name, userData)`: the text.
fn decrypt(state: &mut OpState, args: Vec<OpValue>) -> Result<OpValue, OpError> {
    let data = match args.first() {
        Some(OpValue::Bytes(data)) => &data[..],
        _ => &[],
    };
    let mut found = find(state, &args, 1, Lookup::Look).state;
    let doubtful = matches!(found, KeyState::Missing) && os_crypt::casts_doubt_on_missing(data);
    if doubtful && state.extra::<Absence>().is_none() {
        found = find(state, &args, 1, Lookup::Prove).state;
        match found {
            KeyState::Ready(_) => {}
            KeyState::Missing => state.put_extra(Absence::Proven),
            KeyState::Unavailable => state.put_extra(Absence::Unproven),
        }
    }
    let plain = match found {
        KeyState::Ready(key) => os_crypt::decrypt(&key, data),
        KeyState::Missing => os_crypt::decrypt_without_key(data),
        KeyState::Unavailable => return Err(unavailable()),
    };
    let plain = plain
        .map_err(|err: CryptError| OpError::with_code("ERR_KARUI_DECRYPT", err.to_string()))?;
    Ok(OpValue::String(plain))
}
