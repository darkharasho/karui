//! Randomness and hashing for the global `crypto` and `node:crypto`:
//!
//! - `randomBytes(n)`: `n` bytes from the OS's secure random source;
//! - `hashCreate(algorithm, key?)`: a new hash (`md5`, `sha1`, `sha256` or `sha512`), or an
//!   HMAC when `key` (bytes) is given; returns its resource id;
//! - `hashUpdate(id, bytes)`, `hashCopy(id)` (a new id with the same state so far);
//! - `hashDigest(id)`: the digest as bytes. It ends the hash and frees its resource.

use hmac::{Hmac, Mac};
use sha2::digest::{FixedOutput, Update};

use super::{OpError, OpRegistry, OpState, OpValue};

/// More than any caller needs at once (`getRandomValues` takes at most 65536 bytes).
const MAX_RANDOM_BYTES: f64 = (1u64 << 31) as f64;

pub(super) fn register(registry: &mut OpRegistry) {
    registry.sync("randomBytes", random_bytes);
    registry.sync("hashCreate", hash_create);
    registry.sync("hashUpdate", hash_update);
    registry.sync("hashCopy", hash_copy);
    registry.sync("hashDigest", hash_digest);
}

fn random_bytes(_: &mut OpState, args: Vec<OpValue>) -> Result<OpValue, OpError> {
    let n = match args.first() {
        Some(OpValue::Number(n)) if n.fract() == 0.0 && (0.0..=MAX_RANDOM_BYTES).contains(n) => {
            *n as usize
        }
        _ => {
            return Err(OpError::with_code(
                "ERR_OUT_OF_RANGE",
                "randomBytes(n): n must be an integer from 0 to 2^31",
            ))
        }
    };
    let mut bytes = vec![0u8; n];
    getrandom::fill(&mut bytes).map_err(|e| OpError {
        message: format!("the OS random source failed: {e}"),
        ..OpError::default()
    })?;
    Ok(OpValue::Bytes(bytes))
}

/// A running hash or HMAC.
trait Hasher {
    fn update(&mut self, data: &[u8]);
    fn finish(self: Box<Self>) -> Vec<u8>;
    fn boxed_clone(&self) -> Box<dyn Hasher>;
}

impl<T: Update + FixedOutput + Clone + 'static> Hasher for T {
    fn update(&mut self, data: &[u8]) {
        Update::update(self, data);
    }

    fn finish(self: Box<Self>) -> Vec<u8> {
        self.finalize_fixed().to_vec()
    }

    fn boxed_clone(&self) -> Box<dyn Hasher> {
        Box::new(self.clone())
    }
}

/// The resource a hash id names.
struct HashResource(Box<dyn Hasher>);

fn new_hasher(algorithm: &str, key: Option<&[u8]>) -> Option<Box<dyn Hasher>> {
    fn plain<D: Default + Update + FixedOutput + Clone + 'static>() -> Box<dyn Hasher> {
        Box::new(D::default())
    }
    macro_rules! keyed {
        ($d:ty, $key:expr) => {
            Box::new(
                <Hmac<$d> as Mac>::new_from_slice($key).expect("HMAC takes keys of any length"),
            ) as Box<dyn Hasher>
        };
    }
    Some(match (algorithm, key) {
        ("md5", None) => plain::<md5::Md5>(),
        ("sha1", None) => plain::<sha1::Sha1>(),
        ("sha256", None) => plain::<sha2::Sha256>(),
        ("sha512", None) => plain::<sha2::Sha512>(),
        ("md5", Some(key)) => keyed!(md5::Md5, key),
        ("sha1", Some(key)) => keyed!(sha1::Sha1, key),
        ("sha256", Some(key)) => keyed!(sha2::Sha256, key),
        ("sha512", Some(key)) => keyed!(sha2::Sha512, key),
        _ => return None,
    })
}

fn hash_id(args: &[OpValue]) -> Result<u32, OpError> {
    match args.first() {
        Some(OpValue::Number(n)) if n.fract() == 0.0 && (0.0..=f64::from(u32::MAX)).contains(n) => {
            Ok(*n as u32)
        }
        _ => Err(OpError::with_code(
            "ERR_INVALID_ARG_TYPE",
            "a hash id must be an integer",
        )),
    }
}

fn no_hash() -> OpError {
    OpError::with_code("ERR_CRYPTO_HASH_FINALIZED", "Digest already called")
}

fn hash_create(state: &mut OpState, args: Vec<OpValue>) -> Result<OpValue, OpError> {
    let algorithm = match args.first() {
        Some(OpValue::String(a)) => a.as_str(),
        _ => "",
    };
    let key = match args.get(1) {
        Some(OpValue::Bytes(key)) => Some(key.as_slice()),
        None | Some(OpValue::Undefined) => None,
        _ => {
            return Err(OpError::with_code(
                "ERR_INVALID_ARG_TYPE",
                "an HMAC key must be bytes",
            ))
        }
    };
    let hasher = new_hasher(algorithm, key).ok_or_else(|| {
        OpError::with_code(
            "ERR_OSSL_EVP_UNSUPPORTED",
            "error:0308010C:digital envelope routines::unsupported",
        )
    })?;
    let id = state.resources.add(HashResource(hasher));
    Ok(OpValue::Number(id.into()))
}

fn hash_update(state: &mut OpState, args: Vec<OpValue>) -> Result<OpValue, OpError> {
    let id = hash_id(&args)?;
    let Some(OpValue::Bytes(data)) = args.get(1) else {
        return Err(OpError::with_code(
            "ERR_INVALID_ARG_TYPE",
            "hash data must be bytes",
        ));
    };
    let hash = state
        .resources
        .get::<HashResource>(id)
        .ok_or_else(no_hash)?;
    hash.0.update(data);
    Ok(OpValue::Undefined)
}

fn hash_copy(state: &mut OpState, args: Vec<OpValue>) -> Result<OpValue, OpError> {
    let id = hash_id(&args)?;
    let copy = state
        .resources
        .get::<HashResource>(id)
        .ok_or_else(no_hash)?
        .0
        .boxed_clone();
    let id = state.resources.add(HashResource(copy));
    Ok(OpValue::Number(id.into()))
}

fn hash_digest(state: &mut OpState, args: Vec<OpValue>) -> Result<OpValue, OpError> {
    let id = hash_id(&args)?;
    let hash = state
        .resources
        .take::<HashResource>(id)
        .ok_or_else(no_hash)?;
    Ok(OpValue::Bytes(hash.0.finish()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    fn digest(algorithm: &str, key: Option<&[u8]>, data: &[u8]) -> String {
        let mut h = new_hasher(algorithm, key).unwrap();
        h.update(data);
        hex(&h.finish())
    }

    #[test]
    fn known_digests() {
        assert_eq!(digest("md5", None, b""), "d41d8cd98f00b204e9800998ecf8427e");
        assert_eq!(
            digest("sha1", None, b"abc"),
            "a9993e364706816aba3e25717850c26c9cd0d89d"
        );
        assert_eq!(
            digest("sha256", None, b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert!(digest("sha512", None, b"abc").starts_with("ddaf35a193617aba"));
        // RFC 4231 test case 2.
        assert_eq!(
            digest("sha256", Some(b"Jefe"), b"what do ya want for nothing?"),
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
        assert!(new_hasher("sha3-256", None).is_none());
    }

    #[test]
    fn clones_carry_state() {
        let mut a = new_hasher("sha1", None).unwrap();
        a.update(b"ab");
        let mut b = a.boxed_clone();
        a.update(b"c");
        b.update(b"c");
        assert_eq!(hex(&a.finish()), hex(&b.finish()));
    }
}
