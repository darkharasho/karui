//! `safeStorage`: values encrypted with a key from the system's store. The key is looked up on
//! first use, since that may ask the user to unlock the store.

use std::path::Path;

use karui_js::{OpError, OpRegistry, OpState, OpValue};

use crate::os_crypt::{self, CryptError, Found, Key, KeyState};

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

/// A value was met that needs a stored key, while the store said it had none. One of the two is
/// wrong, and an app that is told "available" may take the value for lost and delete it. So until
/// a lookup finds the key, encryption counts as unavailable and no key is created.
struct KeyExpected;

fn text(args: &[OpValue], i: usize) -> &str {
    match args.get(i) {
        Some(OpValue::String(s)) => s,
        _ => "",
    }
}

/// The key; `args[first]` and the next are the app's name and its `userData` folder, which only
/// JS knows (the app can change them).
fn find(state: &mut OpState, args: &[OpValue], first: usize, create: bool) -> Found {
    if let Some(Storage { backend, key }) = state.extra::<Storage>() {
        return Found { backend, state: KeyState::Ready(key.clone()) };
    }
    let expected = state.extra::<KeyExpected>().is_some();
    let user_data = Path::new(text(args, first + 1));
    let mut found = os_crypt::find_key(text(args, first), user_data, create && !expected);
    match &found.state {
        KeyState::Ready(key) => {
            state.put_extra(Storage { backend: found.backend, key: key.clone() });
        }
        KeyState::Missing if expected => found.state = KeyState::Unavailable,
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
    let found = find(state, &args, 0, false);
    let available = !matches!(found.state, KeyState::Unavailable);
    Ok(OpValue::Object(vec![
        ("available".into(), OpValue::Bool(available)),
        ("backend".into(), OpValue::String(found.backend.into())),
    ]))
}

/// `safeStorageEncrypt(text, name, userData)`: the encrypted bytes.
fn encrypt(state: &mut OpState, args: Vec<OpValue>) -> Result<OpValue, OpError> {
    match find(state, &args, 1, true).state {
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
    let key = match find(state, &args, 1, false).state {
        KeyState::Ready(key) => key,
        KeyState::Missing if os_crypt::needs_stored_key(data) => {
            state.put_extra(KeyExpected);
            return Err(unavailable());
        }
        // What is left was not encrypted, or with the fixed key.
        KeyState::Missing => os_crypt::fixed_key(),
        KeyState::Unavailable => return Err(unavailable()),
    };
    let plain = os_crypt::decrypt(&key, data)
        .map_err(|err: CryptError| OpError::with_code("ERR_KARUI_DECRYPT", err.to_string()))?;
    Ok(OpValue::String(plain))
}
