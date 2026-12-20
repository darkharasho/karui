//! Text encoding ops for `Buffer`, `TextEncoder`/`TextDecoder` and `atob`/`btoa`.
//!
//! Encodings are Node's canonical names (`js/internal/web/text.js` normalises the rest).
//!
//! - `textEncode(string, encoding)`: the bytes of `string` (`Buffer.from(string, encoding)`) for
//!   `utf8`, `hex`, `base64` and `base64url`. Lone surrogates become U+FFFD in UTF-8. `hex` stops
//!   at the first pair that is not hex, `base64` and `base64url` accept either alphabet, skip other
//!   characters and stop at `=`, as Node does. (`latin1`, `ascii` and `utf16le` keep each UTF-16
//!   code unit, lone surrogates included, which a Rust string cannot hold; `encodeString` in
//!   `js/internal/web/text.js` does them.)
//! - `textDecode(bytes, encoding)`: `buffer.toString(encoding)` for `utf8`, `hex`, `base64`,
//!   `base64url`, `latin1` and `ascii`.
//!   Invalid UTF-8 becomes U+FFFD (one per maximal invalid subpart, as in the WHATWG decoder);
//!   `ascii` clears the high bit.
//! - `textDecoderDecode(bytes, encoding, fatal, ignoreBOM)`: the WHATWG decoder for `utf-8` and
//!   `utf-16le`; with `fatal`, invalid input fails with `ERR_ENCODING_INVALID_ENCODED_DATA`.

use super::{OpError, OpRegistry, OpState, OpValue};

pub(super) fn register(registry: &mut OpRegistry) {
    registry.sync("textEncode", encode_op);
    registry.sync("textDecode", decode_op);
    registry.sync("textDecoderDecode", decoder_decode);
}

fn unknown_encoding(encoding: &str) -> OpError {
    OpError::with_code(
        "ERR_UNKNOWN_ENCODING",
        format!("Unknown encoding: {encoding}"),
    )
}

fn string_args(args: &[OpValue], what: &str) -> Result<(String, String), OpError> {
    match (args.first(), args.get(1)) {
        (Some(OpValue::String(a)), Some(OpValue::String(b))) => Ok((a.clone(), b.clone())),
        _ => Err(OpError::with_code(
            "ERR_INVALID_ARG_TYPE",
            format!("{what}(string, encoding)"),
        )),
    }
}

fn encode_op(_: &mut OpState, args: Vec<OpValue>) -> Result<OpValue, OpError> {
    let (text, encoding) = string_args(&args, "textEncode")?;
    encode(&text, &encoding).map(OpValue::Bytes)
}

fn decode_op(_: &mut OpState, args: Vec<OpValue>) -> Result<OpValue, OpError> {
    let mut args = args.into_iter();
    let (Some(OpValue::Bytes(bytes)), Some(OpValue::String(encoding))) = (args.next(), args.next())
    else {
        return Err(OpError::with_code(
            "ERR_INVALID_ARG_TYPE",
            "textDecode(bytes, encoding)",
        ));
    };
    decode(&bytes, &encoding).map(OpValue::String)
}

pub(crate) fn encode(text: &str, encoding: &str) -> Result<Vec<u8>, OpError> {
    Ok(match encoding {
        "utf8" => text.as_bytes().to_vec(),
        "hex" => hex_decode(text),
        "base64" | "base64url" => base64_decode(text),
        other => return Err(unknown_encoding(other)),
    })
}

pub(crate) fn decode(bytes: &[u8], encoding: &str) -> Result<String, OpError> {
    Ok(match encoding {
        "utf8" => String::from_utf8_lossy(bytes).into_owned(),
        "hex" => {
            const DIGITS: &[u8; 16] = b"0123456789abcdef";
            let mut out = String::with_capacity(bytes.len() * 2);
            for b in bytes {
                out.push(DIGITS[usize::from(b >> 4)] as char);
                out.push(DIGITS[usize::from(b & 15)] as char);
            }
            out
        }
        "base64" => base64_encode(bytes, STANDARD, true),
        "base64url" => base64_encode(bytes, URL_SAFE, false),
        "latin1" => bytes.iter().map(|&b| char::from(b)).collect(),
        "ascii" => bytes.iter().map(|&b| char::from(b & 0x7f)).collect(),
        other => return Err(unknown_encoding(other)),
    })
}

fn hex_value(c: u8) -> Option<u8> {
    match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        b'A'..=b'F' => Some(c - b'A' + 10),
        _ => None,
    }
}

fn hex_decode(text: &str) -> Vec<u8> {
    text.as_bytes()
        .as_chunks::<2>()
        .0
        .iter()
        .map_while(|&[hi, lo]| Some((hex_value(hi)? << 4) | hex_value(lo)?))
        .collect()
}

const STANDARD: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
const URL_SAFE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

fn base64_encode(bytes: &[u8], alphabet: &[u8; 64], pad: bool) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = (u32::from(chunk[0]) << 16)
            | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8)
            | u32::from(*chunk.get(2).unwrap_or(&0));
        for i in 0..=chunk.len() {
            out.push(alphabet[((n >> (18 - 6 * i)) & 63) as usize] as char);
        }
        if pad {
            for _ in chunk.len()..3 {
                out.push('=');
            }
        }
    }
    out
}

fn base64_value(c: u8) -> Option<u32> {
    Some(match c {
        b'A'..=b'Z' => c - b'A',
        b'a'..=b'z' => c - b'a' + 26,
        b'0'..=b'9' => c - b'0' + 52,
        b'+' | b'-' => 62,
        b'/' | b'_' => 63,
        _ => return None,
    } as u32)
}

/// Node's lenient decoder: both alphabets, other characters skipped, stops at `=`; a final group
/// of 2 or 3 characters gives 1 or 2 bytes, a lone final character nothing.
fn base64_decode(text: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    let mut acc = 0u32;
    let mut count = 0;
    for &c in text.as_bytes() {
        if c == b'=' {
            break;
        }
        let Some(v) = base64_value(c) else { continue };
        acc = (acc << 6) | v;
        count += 1;
        if count == 4 {
            out.extend_from_slice(&acc.to_be_bytes()[1..]);
            acc = 0;
            count = 0;
        }
    }
    match count {
        2 => out.push((acc >> 4) as u8),
        3 => out.extend_from_slice(&((acc >> 2) as u16).to_be_bytes()),
        _ => {}
    }
    out
}

fn invalid_data(encoding: &str) -> OpError {
    OpError::with_code(
        "ERR_ENCODING_INVALID_ENCODED_DATA",
        format!("The encoded data was not valid for encoding {encoding}"),
    )
}

fn decoder_decode(_: &mut OpState, args: Vec<OpValue>) -> Result<OpValue, OpError> {
    let mut args = args.into_iter();
    let (Some(OpValue::Bytes(bytes)), Some(OpValue::String(encoding))) = (args.next(), args.next())
    else {
        return Err(OpError::with_code(
            "ERR_INVALID_ARG_TYPE",
            "textDecoderDecode(bytes, encoding, fatal, ignoreBOM)",
        ));
    };
    let fatal = matches!(args.next(), Some(OpValue::Bool(true)));
    let ignore_bom = matches!(args.next(), Some(OpValue::Bool(true)));
    whatwg_decode(&bytes, &encoding, fatal, ignore_bom).map(OpValue::String)
}

fn whatwg_decode(
    bytes: &[u8],
    encoding: &str,
    fatal: bool,
    ignore_bom: bool,
) -> Result<String, OpError> {
    match encoding {
        "utf-8" => {
            let bytes = match bytes.strip_prefix(b"\xEF\xBB\xBF") {
                Some(rest) if !ignore_bom => rest,
                _ => bytes,
            };
            if fatal {
                std::str::from_utf8(bytes)
                    .map(str::to_owned)
                    .map_err(|_| invalid_data(encoding))
            } else {
                Ok(String::from_utf8_lossy(bytes).into_owned())
            }
        }
        "utf-16le" => {
            let bytes = match bytes.strip_prefix(b"\xFF\xFE") {
                Some(rest) if !ignore_bom => rest,
                _ => bytes,
            };
            let units = bytes
                .as_chunks::<2>()
                .0
                .iter()
                .map(|&pair| u16::from_le_bytes(pair));
            let mut out = String::with_capacity(bytes.len());
            for c in char::decode_utf16(units) {
                match c {
                    Ok(c) => out.push(c),
                    Err(_) if fatal => return Err(invalid_data(encoding)),
                    Err(_) => out.push(char::REPLACEMENT_CHARACTER),
                }
            }
            if bytes.len() % 2 == 1 {
                if fatal {
                    return Err(invalid_data(encoding));
                }
                out.push(char::REPLACEMENT_CHARACTER);
            }
            Ok(out)
        }
        other => Err(OpError::with_code(
            "ERR_ENCODING_NOT_SUPPORTED",
            format!("The \"{other}\" encoding is not supported"),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_matches_node() {
        for (text, hex) in [
            ("aGk=YQ==", "6869"),
            ("aG k=", "6869"),
            ("a", ""),
            ("aGk", "6869"),
            ("!!aGk", "6869"),
            ("aGVsbG8", "68656c6c6f"),
            ("_-8", "ffef"),
            ("a=b", ""),
            ("YQ", "61"),
        ] {
            assert_eq!(
                decode(&encode(text, "base64").unwrap(), "hex").unwrap(),
                hex,
                "{text}"
            );
        }
        assert_eq!(decode(b"hi?", "base64").unwrap(), "aGk/");
        assert_eq!(decode(b"hi?", "base64url").unwrap(), "aGk_");
        assert_eq!(decode(b"h", "base64").unwrap(), "aA==");
        assert_eq!(decode(b"", "base64").unwrap(), "");
    }

    #[test]
    fn hex_stops_at_the_first_bad_pair() {
        assert_eq!(encode("abzz12", "hex").unwrap(), vec![0xab]);
        assert_eq!(encode("abc", "hex").unwrap(), vec![0xab]);
    }

    #[test]
    fn latin1_and_ascii_decode() {
        assert!(encode("x", "latin1").is_err(), "latin1 is encoded in JS");
        assert_eq!(decode(&[0xe9, 0x80], "ascii").unwrap(), "i\0");
        assert_eq!(decode(&[0xe9], "latin1").unwrap(), "é");
    }

    #[test]
    fn whatwg_utf8() {
        assert_eq!(
            whatwg_decode(&[0xff, 0x61], "utf-8", false, false).unwrap(),
            "\u{FFFD}a"
        );
        assert!(whatwg_decode(&[0xff], "utf-8", true, false).is_err());
        assert_eq!(
            whatwg_decode(b"\xEF\xBB\xBFhi", "utf-8", false, false).unwrap(),
            "hi"
        );
        assert_eq!(
            whatwg_decode(b"\xEF\xBB\xBFhi", "utf-8", false, true).unwrap(),
            "\u{FEFF}hi"
        );
    }

    #[test]
    fn whatwg_utf16le() {
        assert_eq!(
            whatwg_decode(&[0x68, 0, 0xac, 0x20], "utf-16le", false, false).unwrap(),
            "h€"
        );
        assert_eq!(
            whatwg_decode(&[0x00, 0xd8, 0x61], "utf-16le", false, false).unwrap(),
            "\u{FFFD}\u{FFFD}"
        );
        assert!(whatwg_decode(&[0x00, 0xd8], "utf-16le", true, false).is_err());
    }
}
