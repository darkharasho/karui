//! Chromium's encrypted value formats, which `safeStorage` has to match byte for byte.
//!
//! Linux values are `v10` (a fixed password) or `v11` (a password kept in a wallet), then
//! AES-128-CBC. Windows values are `v10`, a nonce, then AES-256-GCM's ciphertext and tag.

#[cfg(target_os = "linux")]
mod linux;
#[cfg(windows)]
mod windows;

use std::fmt;
use std::path::Path;

use aes::Aes128;
use aes_gcm::aead::Aead;
use aes_gcm::{Aes256Gcm, KeyInit};
use cbc::cipher::block_padding::Pkcs7;
use cbc::cipher::{BlockModeDecrypt, BlockModeEncrypt, KeyIvInit};

/// The password behind every `v10` value on Linux.
const FIXED_PASSWORD: &[u8] = b"peanuts";
const IV: [u8; 16] = [b' '; 16];
const NONCE_LEN: usize = 12;
const TAG_LEN: usize = 16;

/// No `Debug`: a key must not end up in a log.
#[derive(Clone)]
pub(crate) enum Key {
    /// From [`linux_key`] of the wallet's password.
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    LinuxKeyring([u8; 16]),
    /// From [`linux_key`] of the fixed password, for when there is no wallet.
    LinuxFixed([u8; 16]),
    /// The bytes in `Local State`.
    #[cfg_attr(not(windows), allow(dead_code))]
    Windows([u8; 32]),
}

/// What a platform's key store answered.
#[cfg_attr(not(any(target_os = "linux", windows)), allow(dead_code))]
pub(crate) enum KeyState {
    Ready(Key),
    /// The store is open and shows no key. Only [`Lookup::Create`] makes one.
    Missing,
    /// Locked, refused, not running, unreadable or failing: there may be a key, so none is ever created.
    Unavailable,
}

/// How far [`find_key`] goes when the store shows no key.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Lookup {
    /// It believes the store, which may also say so when it could not look.
    Look,
    /// It answers `Missing` only if the store has proved that there is no key.
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    Prove,
    /// It creates a key, after the same proof.
    Create,
}

pub(crate) struct Found {
    /// What `getSelectedStorageBackend()` calls the store.
    pub backend: &'static str,
    pub state: KeyState,
}

/// What `getSelectedStorageBackend()` answers, without touching the store.
#[cfg(target_os = "linux")]
pub(crate) fn backend() -> &'static str {
    linux::backend()
}

#[cfg(not(target_os = "linux"))]
pub(crate) fn backend() -> &'static str {
    "unknown"
}

/// Looks up the key the app named `app_name` encrypts with. It may wait for the user to unlock
/// the store.
#[cfg(target_os = "linux")]
pub(crate) fn find_key(app_name: &str, _user_data: &Path, lookup: Lookup) -> Found {
    linux::find_key(app_name, lookup)
}

#[cfg(windows)]
pub(crate) fn find_key(_app_name: &str, user_data: &Path, lookup: Lookup) -> Found {
    // A `Local State` that can be read is proof enough.
    Found { backend: backend(), state: windows::find_key(user_data, lookup == Lookup::Create) }
}

/// No other system has a key store here.
#[cfg(not(any(target_os = "linux", windows)))]
pub(crate) fn find_key(_app_name: &str, _user_data: &Path, _lookup: Lookup) -> Found {
    Found { backend: "unknown", state: KeyState::Unavailable }
}

/// Says nothing about the value or the key.
#[derive(Debug)]
pub(crate) enum CryptError {
    UnknownFormat,
    WrongKey,
}

impl fmt::Display for CryptError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            CryptError::UnknownFormat => "the value is not in a known encrypted format",
            CryptError::WrongKey => "the value cannot be decrypted with this key",
        })
    }
}

impl std::error::Error for CryptError {}

/// Whether `data` was encrypted with a key from a store that can say "none" when it has one.
pub(crate) fn casts_doubt_on_missing(data: &[u8]) -> bool {
    cfg!(target_os = "linux") && data.starts_with(b"v11")
}

/// Reads what needs no stored key: an empty value and, on Linux, `v10`.
pub(crate) fn decrypt_without_key(data: &[u8]) -> Result<String, CryptError> {
    if !cfg!(target_os = "linux") && data.starts_with(b"v10") {
        return Err(CryptError::WrongKey);
    }
    decrypt(&fixed_key(), data)
}

/// The key of `v10` values on Linux, which reads them when there is no other.
fn fixed_key() -> Key {
    Key::LinuxFixed(linux_key(FIXED_PASSWORD))
}

/// Chromium's Linux key derivation: one round of PBKDF2-HMAC-SHA1.
pub(crate) fn linux_key(password: &[u8]) -> [u8; 16] {
    let mut key = [0; 16];
    pbkdf2::pbkdf2_hmac::<sha1::Sha1>(password, b"saltysalt", 1, &mut key);
    key
}

pub(crate) fn encrypt(key: &Key, plain: &str) -> Vec<u8> {
    match key {
        // As Chromium: an empty string is not encrypted.
        Key::LinuxKeyring(_) | Key::LinuxFixed(_) if plain.is_empty() => Vec::new(),
        Key::LinuxKeyring(key) => encrypt_cbc(b"v11", key, plain),
        Key::LinuxFixed(key) => encrypt_cbc(b"v10", key, plain),
        Key::Windows(key) => {
            let mut nonce = [0; NONCE_LEN];
            getrandom::fill(&mut nonce).expect("the system's random number generator");
            let sealed = Aes256Gcm::new(key.into())
                .encrypt(&nonce.into(), plain.as_bytes())
                .expect("the value fits in one AES-GCM message");
            [&b"v10"[..], &nonce, &sealed].concat()
        }
    }
}

pub(crate) fn decrypt(key: &Key, data: &[u8]) -> Result<String, CryptError> {
    // As Chromium, also on Windows, where it never writes one.
    if data.is_empty() {
        return Ok(String::new());
    }
    let (version, body) = data.split_at_checked(3).ok_or(CryptError::UnknownFormat)?;
    match (key, version) {
        // As Chromium: `v10` means the fixed password, whatever key this session encrypts with.
        (Key::LinuxKeyring(_) | Key::LinuxFixed(_), b"v10") => {
            decrypt_linux(&linux_key(FIXED_PASSWORD), body)
        }
        (Key::LinuxKeyring(key), b"v11") => decrypt_linux(key, body),
        (Key::LinuxFixed(_), b"v11") => Err(CryptError::WrongKey),
        (Key::Windows(key), b"v10") => {
            if body.len() < NONCE_LEN + TAG_LEN {
                return Err(CryptError::UnknownFormat);
            }
            let (nonce, sealed) = body.split_at(NONCE_LEN);
            let nonce: [u8; NONCE_LEN] = nonce.try_into().expect("split at the nonce's length");
            let plain = Aes256Gcm::new(key.into())
                .decrypt(&nonce.into(), sealed)
                .map_err(|_| CryptError::WrongKey)?;
            text(plain)
        }
        _ => Err(CryptError::UnknownFormat),
    }
}

fn text(plain: Vec<u8>) -> Result<String, CryptError> {
    String::from_utf8(plain).map_err(|_| CryptError::WrongKey)
}

/// As Chromium, a value the key does not open is tried with an empty password's: some versions
/// wrote those when the wallet failed.
fn decrypt_linux(key: &[u8; 16], body: &[u8]) -> Result<String, CryptError> {
    let open = |key: &[u8; 16]| decrypt_cbc(key, body).and_then(text);
    open(key).or_else(|err| match err {
        CryptError::WrongKey => open(&linux_key(b"")),
        CryptError::UnknownFormat => Err(err),
    })
}

fn encrypt_cbc(version: &[u8; 3], key: &[u8; 16], plain: &str) -> Vec<u8> {
    let sealed = cbc::Encryptor::<Aes128>::new(key.into(), &IV.into())
        .encrypt_padded_vec::<Pkcs7>(plain.as_bytes());
    [&version[..], &sealed].concat()
}

fn decrypt_cbc(key: &[u8; 16], body: &[u8]) -> Result<Vec<u8>, CryptError> {
    if body.is_empty() || !body.len().is_multiple_of(IV.len()) {
        return Err(CryptError::UnknownFormat);
    }
    cbc::Decryptor::<Aes128>::new(key.into(), &IV.into())
        .decrypt_padded_vec::<Pkcs7>(body)
        .map_err(|_| CryptError::WrongKey)
}

#[cfg(test)]
mod tests {
    use super::*;

    const OPENSSL_SECRET: [u8; 16] = 0x5c865d54c5041625114957bacfe96faf_u128.to_be_bytes();

    #[test]
    fn linux_values_use_chromiums_layout() {
        let key = Key::LinuxKeyring(linux_key(b"peanuts"));
        let data = encrypt(&key, "secret");
        assert_eq!(&data[..3], b"v11");
        assert_eq!(data.len(), 3 + 16);
        assert_eq!(decrypt(&key, &data).unwrap(), "secret");
    }

    #[test]
    fn the_fixed_password_writes_v10() {
        assert_eq!(&encrypt(&Key::LinuxFixed(linux_key(b"peanuts")), "x")[..3], b"v10");
    }

    #[test]
    fn linux_v10_is_read_with_the_fixed_password_under_either_linux_key() {
        let data = encrypt(&Key::LinuxFixed(linux_key(b"peanuts")), "secret");
        let keyring = Key::LinuxKeyring(linux_key(b"from the wallet"));
        assert_eq!(decrypt(&keyring, &data).unwrap(), "secret");
        let other = Key::LinuxFixed(linux_key(b"not peanuts"));
        assert_eq!(decrypt(&other, &data).unwrap(), "secret");
    }

    #[test]
    fn linux_v11_needs_the_keyring_key() {
        let password = linux_key(b"from the wallet");
        let data = encrypt(&Key::LinuxKeyring(password), "secret");
        assert!(matches!(decrypt(&Key::LinuxFixed(password), &data), Err(CryptError::WrongKey)));
    }

    /// Bytes from `openssl kdf` and `openssl enc` with Chromium's parameters.
    #[test]
    fn linux_bytes_match_openssl() {
        let key = Key::LinuxKeyring(linux_key(b"peanuts"));
        let mut expected = b"v11".to_vec();
        expected.extend(OPENSSL_SECRET);
        assert_eq!(encrypt(&key, "secret"), expected);
    }

    /// The GCM specification's test case 14: zero key, nonce and block.
    #[test]
    fn windows_reads_a_published_aes_gcm_vector() {
        let mut data = b"v10".to_vec();
        data.extend([0; 12]);
        data.extend(0xcea7403d4d606b6e074ec5d3baf39d18_u128.to_be_bytes());
        data.extend(0xd0d1c8a799996bf0265b98b5d48ab919_u128.to_be_bytes());
        assert_eq!(decrypt(&Key::Windows([0; 32]), &data).unwrap(), "\0".repeat(16));
    }

    #[test]
    fn windows_values_are_v10_nonce_ciphertext_tag() {
        let key = Key::Windows([7; 32]);
        let data = encrypt(&key, "secret");
        assert_eq!((&data[..3], data.len()), (&b"v10"[..], 3 + 12 + 6 + 16));
        assert_ne!(data, encrypt(&key, "secret")); // a fresh nonce each time
        assert_eq!(decrypt(&key, &data).unwrap(), "secret");
    }

    #[test]
    fn a_wrong_key_short_or_unprefixed_value_is_an_error() {
        let data = encrypt(&Key::Windows([7; 32]), "secret");
        assert!(matches!(decrypt(&Key::Windows([8; 32]), &data), Err(CryptError::WrongKey)));
        // Not an error: Electron 44.8.0 on Windows reads an empty buffer as an empty string too.
        assert_eq!(decrypt(&Key::Windows([7; 32]), b"").unwrap(), "");
        for bad in [&b"v1"[..], b"v10", b"v11abc", b"plain text"] {
            for key in [Key::Windows([7; 32]), Key::LinuxKeyring([7; 16])] {
                assert!(matches!(decrypt(&key, bad), Err(CryptError::UnknownFormat)));
            }
        }
        let data = encrypt(&Key::LinuxKeyring(linux_key(b"one")), "secret");
        let other = Key::LinuxKeyring(linux_key(b"another"));
        assert!(matches!(decrypt(&other, &data), Err(CryptError::WrongKey)));
    }

    #[test]
    fn linux_leaves_an_empty_string_empty() {
        for key in [Key::LinuxKeyring([7; 16]), fixed_key()] {
            assert_eq!(encrypt(&key, ""), b"");
            assert_eq!(decrypt(&key, b"").unwrap(), "");
        }
    }

    /// `probe` with an empty password's key; Electron 44.8.0 reads both with another key in use.
    #[test]
    fn linux_falls_back_to_an_empty_password() {
        const PROBE: [u8; 16] = 0x8a22bcd597906e341f00ce757ff9d7e6_u128.to_be_bytes();
        let key = Key::LinuxKeyring(linux_key(b"from the wallet"));
        for version in [b"v10", b"v11"] {
            assert_eq!(decrypt(&key, &[&version[..], &PROBE].concat()).unwrap(), "probe");
        }
    }
}
