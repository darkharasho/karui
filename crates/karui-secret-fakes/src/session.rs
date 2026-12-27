//! How a Secret Service session carries secrets: as they are, or encrypted with a key agreed by
//! Diffie-Hellman (`dh-ietf1024-sha256-aes128-cbc-pkcs7`).

use aes::Aes128;
use cbc::cipher::block_padding::Pkcs7;
use cbc::cipher::{BlockModeDecrypt, BlockModeEncrypt, KeyIvInit};
use num_bigint::BigUint;

/// The prime of RFC 2409's Second Oakley Group; its generator is 2.
const PRIME: &str = "\
    FFFFFFFFFFFFFFFFC90FDAA22168C234C4C6628B80DC1CD129024E088A67CC74\
    020BBEA63B139B22514A08798E3404DDEF9519B3CD3A431B302B0A6DF25F1437\
    4FE1356D6D51C245E485B576625E7EC6F44C42E9A637ED6B0BFF5CB6F406B7ED\
    EE386BFB5A899FA5AE9F24117C4B1FE649286651ECE65381FFFFFFFFFFFFFFFF";
const PRIME_LEN: usize = 128;
/// Fixed: the fake protects nothing.
const PRIVATE: [u8; 32] = [0x5a; 32];
const IV: [u8; 16] = [0x17; 16];

#[derive(Clone)]
pub(crate) enum SessionKey {
    Plain,
    Aes([u8; 16]),
}

impl SessionKey {
    /// The key shared with the holder of `theirs`, and our public key.
    pub(crate) fn agree(theirs: &[u8]) -> (SessionKey, Vec<u8>) {
        let prime = BigUint::parse_bytes(PRIME.as_bytes(), 16).expect("a hexadecimal number");
        let private = BigUint::from_bytes_be(&PRIVATE);
        let public = BigUint::from(2u8).modpow(&private, &prime).to_bytes_be();
        let shared = BigUint::from_bytes_be(theirs).modpow(&private, &prime).to_bytes_be();
        let mut padded = [0; PRIME_LEN];
        padded[PRIME_LEN - shared.len()..].copy_from_slice(&shared);
        let mut key = [0; 16];
        hkdf::Hkdf::<sha2::Sha256>::new(None, &padded)
            .expand(&[], &mut key)
            .expect("16 bytes is a valid length");
        (SessionKey::Aes(key), public)
    }

    /// The secret's parameters and value on the wire.
    pub(crate) fn seal(&self, plain: &[u8]) -> (Vec<u8>, Vec<u8>) {
        match self {
            SessionKey::Plain => (Vec::new(), plain.to_vec()),
            SessionKey::Aes(key) => {
                let cipher = cbc::Encryptor::<Aes128>::new(key.into(), &IV.into());
                (IV.to_vec(), cipher.encrypt_padded_vec::<Pkcs7>(plain))
            }
        }
    }

    pub(crate) fn open(&self, parameters: &[u8], value: &[u8]) -> Vec<u8> {
        match self {
            SessionKey::Plain => value.to_vec(),
            SessionKey::Aes(key) => {
                let iv: [u8; 16] = parameters.try_into().expect("a 16-byte IV");
                cbc::Decryptor::<Aes128>::new(key.into(), &iv.into())
                    .decrypt_padded_vec::<Pkcs7>(value)
                    .expect("a secret encrypted for this session")
            }
        }
    }
}
