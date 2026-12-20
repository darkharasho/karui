//! zlib's three formats for `node:zlib`, on flate2 (miniz_oxide):
//!
//! - `zlibSync(mode, bytes, level)` runs one whole-buffer operation on this thread;
//!   `zlibAsync(...)` runs it on the blocking pool and returns a Promise.
//! - `mode` is `deflate`, `inflate` (zlib format), `gzip`, `gunzip`, `deflateRaw` or
//!   `inflateRaw`; `level` is -1 (the default, 6) to 9 and only matters when compressing.
//!
//! The zlib and gzip headers and trailers are written and checked here, as zlib does, so errors
//! carry zlib's message, `code` and `errno`: `incorrect header check` (`Z_DATA_ERROR`, -3),
//! `unexpected end of file` (`Z_BUF_ERROR`, -5), `Missing dictionary` (`Z_NEED_DICT`, 2) and so
//! on. miniz_oxide does not say why a deflate stream is corrupt, so a corrupt stream is
//! `invalid block type` when its first block has the reserved type 3, as zlib says, and
//! `invalid deflate data` otherwise.
//!
//! `gunzip` reads gzip members one after another, as Node does: after a member, any byte but a
//! zero starts the next member. `inflate` and `inflateRaw` ignore what follows the stream.

use std::io::Write as _;

use flate2::{Compression, Crc, Decompress, FlushDecompress, Status};

use super::{LocalBoxFuture, OpError, OpRegistry, OpState, OpValue};

pub(super) fn register(registry: &mut OpRegistry) {
    registry.sync("zlibSync", |_: &mut OpState, args| {
        let (mode, input, level) = parse_args(args)?;
        run(mode, &input, level).map(OpValue::Bytes)
    });
    registry.async_op("zlibAsync", |_, args| zlib_async(args));
}

fn zlib_async(args: Vec<OpValue>) -> LocalBoxFuture<'static, Result<OpValue, OpError>> {
    let parsed = parse_args(args);
    Box::pin(async move {
        let (mode, input, level) = parsed?;
        tokio::task::spawn_blocking(move || run(mode, &input, level).map(OpValue::Bytes))
            .await
            .unwrap_or_else(|e| {
                Err(OpError {
                    message: format!("internal error in a zlib op: {e}"),
                    ..OpError::default()
                })
            })
    })
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Mode {
    Deflate,
    Inflate,
    Gzip,
    Gunzip,
    DeflateRaw,
    InflateRaw,
}

fn parse_args(args: Vec<OpValue>) -> Result<(Mode, Vec<u8>, i32), OpError> {
    let mut args = args.into_iter();
    let mode = match args.next() {
        Some(OpValue::String(m)) => match m.as_str() {
            "deflate" => Mode::Deflate,
            "inflate" => Mode::Inflate,
            "gzip" => Mode::Gzip,
            "gunzip" => Mode::Gunzip,
            "deflateRaw" => Mode::DeflateRaw,
            "inflateRaw" => Mode::InflateRaw,
            _ => return Err(bad_arg("unknown zlib mode")),
        },
        _ => return Err(bad_arg("the zlib mode must be a string")),
    };
    let input = match args.next() {
        Some(OpValue::Bytes(b)) => b,
        _ => return Err(bad_arg("the zlib input must be bytes")),
    };
    let level = match args.next() {
        None | Some(OpValue::Undefined) => -1,
        Some(OpValue::Number(n)) if n.fract() == 0.0 && (-1.0..=9.0).contains(&n) => n as i32,
        _ => return Err(bad_arg("the zlib level must be an integer from -1 to 9")),
    };
    Ok((mode, input, level))
}

fn bad_arg(message: &str) -> OpError {
    OpError::with_code("ERR_INVALID_ARG_VALUE", message)
}

/// A zlib error, with zlib's `code`, `errno` and message.
#[derive(Debug, PartialEq)]
struct ZError {
    code: &'static str,
    errno: i32,
    message: &'static str,
}

const fn data_error(message: &'static str) -> ZError {
    ZError {
        code: "Z_DATA_ERROR",
        errno: -3,
        message,
    }
}

const UNEXPECTED_END: ZError = ZError {
    code: "Z_BUF_ERROR",
    errno: -5,
    message: "unexpected end of file",
};

const NEED_DICT: ZError = ZError {
    code: "Z_NEED_DICT",
    errno: 2,
    message: "Missing dictionary",
};

impl From<ZError> for OpError {
    fn from(e: ZError) -> OpError {
        OpError {
            code: Some(e.code.to_owned()),
            errno: Some(e.errno),
            message: e.message.to_owned(),
            ..OpError::default()
        }
    }
}

fn run(mode: Mode, input: &[u8], level: i32) -> Result<Vec<u8>, OpError> {
    // zlib's Z_DEFAULT_COMPRESSION.
    let level = if level < 0 { 6 } else { level as u32 };
    Ok(match mode {
        Mode::Deflate => deflate_zlib(input, level),
        Mode::Gzip => deflate_gzip(input, level),
        Mode::DeflateRaw => deflate_raw(input, level),
        Mode::Inflate => inflate_zlib(input)?,
        Mode::Gunzip => inflate_gzip(input)?,
        Mode::InflateRaw => inflate_raw(input)?.0,
    })
}

// --- Compression -------------------------------------------------------------------------------

fn deflate_raw(input: &[u8], level: u32) -> Vec<u8> {
    let mut encoder = flate2::write::DeflateEncoder::new(Vec::new(), Compression::new(level));
    encoder
        .write_all(input)
        .expect("writing to a Vec cannot fail");
    encoder.finish().expect("writing to a Vec cannot fail")
}

/// The zlib header zlib writes: 32K window, deflate, and the level as FLEVEL.
fn zlib_header(level: u32) -> [u8; 2] {
    let flevel = match level {
        0 | 1 => 0,
        2..=5 => 1,
        6 => 2,
        _ => 3,
    };
    let mut header: u16 = (0x78 << 8) | (flevel << 6);
    header += 31 - header % 31;
    header.to_be_bytes()
}

fn deflate_zlib(input: &[u8], level: u32) -> Vec<u8> {
    let mut out = zlib_header(level).to_vec();
    out.extend(deflate_raw(input, level));
    out.extend(adler32(input).to_be_bytes());
    out
}

/// zlib's OS_CODE for the gzip header.
const GZIP_OS: u8 = if cfg!(windows) {
    10
} else if cfg!(target_os = "macos") {
    19
} else {
    3
};

fn deflate_gzip(input: &[u8], level: u32) -> Vec<u8> {
    // No mtime or name, as zlib writes it for Node; XFL marks the fastest and best levels.
    let xfl = match level {
        9 => 2,
        0 | 1 => 4,
        _ => 0,
    };
    let mut out = vec![0x1f, 0x8b, 8, 0, 0, 0, 0, 0, xfl, GZIP_OS];
    out.extend(deflate_raw(input, level));
    let mut crc = Crc::new();
    crc.update(input);
    out.extend(crc.sum().to_le_bytes());
    out.extend((input.len() as u32).to_le_bytes());
    out
}

// --- Decompression -----------------------------------------------------------------------------

/// Inflates the raw deflate stream at the start of `input`: the data and how many bytes of
/// `input` the stream took.
fn inflate_raw(input: &[u8]) -> Result<(Vec<u8>, usize), ZError> {
    let mut inflater = Decompress::new(false);
    let mut out = Vec::with_capacity(input.len().saturating_mul(3).clamp(64, 1 << 20));
    loop {
        if out.len() == out.capacity() {
            out.reserve(out.capacity());
        }
        let consumed = inflater.total_in() as usize;
        let produced = out.len();
        let status = inflater
            .decompress_vec(&input[consumed..], &mut out, FlushDecompress::None)
            .map_err(|_| corrupt(input))?;
        let consumed_now = inflater.total_in() as usize;
        match status {
            Status::StreamEnd => return Ok((out, consumed_now)),
            // Out of input with room left for output: the stream is cut short.
            _ if consumed_now == input.len() && out.len() < out.capacity() => {
                return Err(UNEXPECTED_END)
            }
            _ if consumed_now == consumed
                && out.len() == produced
                && out.len() < out.capacity() =>
            {
                return Err(UNEXPECTED_END)
            }
            _ => {}
        }
    }
}

/// zlib's message for a corrupt deflate stream, as far as it can be told without zlib.
fn corrupt(stream: &[u8]) -> ZError {
    match stream.first() {
        Some(b) if (b >> 1) & 3 == 3 => data_error("invalid block type"),
        _ => data_error("invalid deflate data"),
    }
}

fn inflate_zlib(input: &[u8]) -> Result<Vec<u8>, ZError> {
    let [cmf, flg, ..] = *input else {
        return Err(UNEXPECTED_END);
    };
    if (u16::from(cmf) << 8 | u16::from(flg)) % 31 != 0 {
        return Err(data_error("incorrect header check"));
    }
    if cmf & 0x0f != 8 {
        return Err(data_error("unknown compression method"));
    }
    if (cmf >> 4) + 8 > 15 {
        return Err(data_error("invalid window size"));
    }
    if flg & 0x20 != 0 {
        if input.len() < 6 {
            return Err(UNEXPECTED_END);
        }
        return Err(NEED_DICT);
    }
    let body = &input[2..];
    let (out, used) = inflate_raw(body)?;
    let trailer = body.get(used..used + 4).ok_or(UNEXPECTED_END)?;
    if trailer != adler32(&out).to_be_bytes() {
        return Err(data_error("incorrect data check"));
    }
    Ok(out)
}

fn inflate_gzip(input: &[u8]) -> Result<Vec<u8>, ZError> {
    let mut out = Vec::new();
    let mut rest = input;
    loop {
        let used = gzip_member(rest, &mut out)?;
        rest = &rest[used..];
        // Zero bytes after a member are padding; anything else is the next member.
        if rest.first().is_none_or(|&b| b == 0) {
            return Ok(out);
        }
    }
}

/// Inflates the gzip member at the start of `input` onto `out`; how many bytes it took.
fn gzip_member(input: &[u8], out: &mut Vec<u8>) -> Result<usize, ZError> {
    const FHCRC: u8 = 2;
    const FEXTRA: u8 = 4;
    const FNAME: u8 = 8;
    const FCOMMENT: u8 = 16;
    let byte = |i: usize| input.get(i).copied().ok_or(UNEXPECTED_END);
    // zlib checks each field as it arrives, so a short header is an early end only once the
    // fields before it pass.
    if byte(0)? != 0x1f || byte(1)? != 0x8b {
        return Err(data_error("incorrect header check"));
    }
    if byte(2)? != 8 {
        return Err(data_error("unknown compression method"));
    }
    let flags = byte(3)?;
    if flags & 0xe0 != 0 {
        return Err(data_error("unknown header flags set"));
    }
    let mut pos = 10;
    if input.len() < pos {
        return Err(UNEXPECTED_END);
    }
    if flags & FEXTRA != 0 {
        let len = usize::from(u16::from_le_bytes([byte(pos)?, byte(pos + 1)?]));
        pos += 2 + len;
    }
    for flag in [FNAME, FCOMMENT] {
        if flags & flag != 0 {
            let end = input
                .get(pos..)
                .and_then(|s| s.iter().position(|&b| b == 0))
                .ok_or(UNEXPECTED_END)?;
            pos += end + 1;
        }
    }
    if flags & FHCRC != 0 {
        let stored = u16::from_le_bytes([byte(pos)?, byte(pos + 1)?]);
        let mut crc = Crc::new();
        crc.update(&input[..pos]);
        if stored != crc.sum() as u16 {
            return Err(data_error("header crc mismatch"));
        }
        pos += 2;
    }
    let body = input.get(pos..).ok_or(UNEXPECTED_END)?;
    let (data, used) = inflate_raw(body)?;
    let trailer = body.get(used..used + 8).ok_or(UNEXPECTED_END)?;
    let mut crc = Crc::new();
    crc.update(&data);
    if trailer[..4] != crc.sum().to_le_bytes() {
        return Err(data_error("incorrect data check"));
    }
    if trailer[4..] != (data.len() as u32).to_le_bytes() {
        return Err(data_error("incorrect length check"));
    }
    out.extend(data);
    Ok(pos + used + 8)
}

fn adler32(data: &[u8]) -> u32 {
    const MOD: u32 = 65521;
    let (mut a, mut b) = (1u32, 0u32);
    // 5552 bytes is the most that can be summed before `b` could overflow.
    for chunk in data.chunks(5552) {
        for &byte in chunk {
            a += u32::from(byte);
            b += a;
        }
        a %= MOD;
        b %= MOD;
    }
    (b << 16) | a
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adler32_matches_known_values() {
        assert_eq!(adler32(b""), 1);
        assert_eq!(adler32(b"Wikipedia"), 0x11e6_0398);
        let big = vec![0xffu8; 100_000];
        // Computed byte by byte with the modulus taken each step.
        let (mut a, mut b) = (1u64, 0u64);
        for &x in &big {
            a = (a + u64::from(x)) % 65521;
            b = (b + a) % 65521;
        }
        assert_eq!(adler32(&big), ((b << 16) | a) as u32);
    }

    #[test]
    fn zlib_headers_match_zlib() {
        assert_eq!(zlib_header(6), [0x78, 0x9c]);
        assert_eq!(zlib_header(1), [0x78, 0x01]);
        assert_eq!(zlib_header(0), [0x78, 0x01]);
        assert_eq!(zlib_header(4), [0x78, 0x5e]);
        assert_eq!(zlib_header(9), [0x78, 0xda]);
    }

    #[test]
    fn round_trips() {
        let data: Vec<u8> = (0..100_000u32).map(|i| (i % 251) as u8).collect();
        for level in [0, 1, 6, 9] {
            assert_eq!(inflate_zlib(&deflate_zlib(&data, level)).unwrap(), data);
            assert_eq!(inflate_gzip(&deflate_gzip(&data, level)).unwrap(), data);
            assert_eq!(inflate_raw(&deflate_raw(&data, level)).unwrap().0, data);
        }
    }

    #[test]
    fn gzip_header_fields_are_skipped() {
        // FEXTRA, FNAME, FCOMMENT and FHCRC.
        let mut member = vec![0x1f, 0x8b, 8, 4 | 8 | 16 | 2, 0, 0, 0, 0, 0, 3];
        member.extend([2, 0, b'x', b'y']);
        member.extend(b"name\0comment\0");
        let mut crc = Crc::new();
        crc.update(&member);
        member.extend((crc.sum() as u16).to_le_bytes());
        let plain = deflate_gzip(b"hi", 6);
        member.extend(&plain[10..]);
        assert_eq!(inflate_gzip(&member).unwrap(), b"hi");
        // The header CRC covers the header.
        member[12] ^= 1;
        assert_eq!(
            inflate_gzip(&member),
            Err(data_error("header crc mismatch"))
        );
    }

    #[test]
    fn truncation_is_unexpected_end() {
        let gz = deflate_gzip(b"hello hello hello", 6);
        for cut in 0..gz.len() {
            assert_eq!(
                inflate_gzip(&gz[..cut]),
                Err(UNEXPECTED_END),
                "cut at {cut}"
            );
        }
        let z = deflate_zlib(b"hello hello hello", 6);
        for cut in 0..z.len() {
            assert_eq!(inflate_zlib(&z[..cut]), Err(UNEXPECTED_END), "cut at {cut}");
        }
    }
}
