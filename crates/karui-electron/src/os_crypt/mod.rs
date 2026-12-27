//! Chromium's encrypted value formats, which `safeStorage` has to match byte for byte.
//!
//! Linux values are `v10` (a fixed password) or `v11` (a password kept in a wallet), then
//! AES-128-CBC. Windows values are `v10`, a nonce, then AES-256-GCM's ciphertext and tag.

use std::fmt;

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
pub(crate) enum Key {
    /// From [`linux_key`] of the wallet's password.
    LinuxKeyring([u8; 16]),
    /// From [`linux_key`] of the fixed password, for when there is no wallet.
    LinuxFixed([u8; 16]),
    Windows([u8; 32]),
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

/// Chromium's Linux key derivation: one round of PBKDF2-HMAC-SHA1.
pub(crate) fn linux_key(password: &[u8]) -> [u8; 16] {
    let mut key = [0; 16];
    pbkdf2::pbkdf2_hmac::<sha1::Sha1>(password, b"saltysalt", 1, &mut key);
    key
}

pub(crate) fn encrypt(key: &Key, plain: &str) -> Vec<u8> {
    match key {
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
    let (version, body) = data.split_at_checked(3).ok_or(CryptError::UnknownFormat)?;
    let plain = match (key, version) {
        // As Chromium: `v10` means the fixed password, whatever key this session encrypts with.
        (Key::LinuxKeyring(_) | Key::LinuxFixed(_), b"v10") => {
            decrypt_cbc(&linux_key(FIXED_PASSWORD), body)?
        }
        (Key::LinuxKeyring(key), b"v11") => decrypt_cbc(key, body)?,
        (Key::LinuxFixed(_), b"v11") => return Err(CryptError::WrongKey),
        (Key::Windows(key), b"v10") => {
            if body.len() < NONCE_LEN + TAG_LEN {
                return Err(CryptError::UnknownFormat);
            }
            let (nonce, sealed) = body.split_at(NONCE_LEN);
            let nonce: [u8; NONCE_LEN] = nonce.try_into().expect("split at the nonce's length");
            Aes256Gcm::new(key.into())
                .decrypt(&nonce.into(), sealed)
                .map_err(|_| CryptError::WrongKey)?
        }
        _ => return Err(CryptError::UnknownFormat),
    };
    String::from_utf8(plain).map_err(|_| CryptError::WrongKey)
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
        for bad in [&b""[..], b"v1", b"v10", b"v11abc", b"plain text"] {
            assert!(decrypt(&Key::Windows([7; 32]), bad).is_err());
            assert!(decrypt(&Key::LinuxKeyring([7; 16]), bad).is_err());
        }
    }
}
