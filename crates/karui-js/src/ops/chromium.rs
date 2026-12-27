//! What makes a request of `fetchStart` behave as one of Chromium's network stack, which
//! Electron's `net` module shows: its error names, and its content decoding.
//!
//! Chromium decodes `gzip`, `deflate` and `br` (and zstd, which is not asked for here), leaves
//! the response's headers as they came, and refuses an encoding the request did not accept. An
//! encoding it does not know turns decoding off. What follows the end of the encoded data is
//! ignored, and data that stops early is not an error: the length of the body is what tells.

use std::io;
use std::pin::Pin;
use std::task::{Context, Poll};

use brotli::{BrotliDecompressStream, BrotliResult, BrotliState, HeapAlloc, HuffmanCode};
use bytes::{Buf, Bytes};
use flate2::{Decompress, FlushDecompress, Status};
use futures_core::Stream;
use reqwest::header::{HeaderMap, ACCEPT_ENCODING, CONTENT_ENCODING};

use super::OpError;

/// The most decoded at a time. A few bytes can stand for hundreds of megabytes (brotli's most of
/// all), so the output is made only as it is read.
const OUTPUT_STEP: usize = 32 * 1024;

/// The connection closed with the response still to come. In its body, [`Body`] has other names.
const CLOSED_EARLY: &str = "ERR_EMPTY_RESPONSE";

pub(super) fn net_error(name: &str) -> OpError {
    OpError::with_code(name, format!("net::{name}"))
}

/// Chromium's name for why `err` happened.
pub(super) fn error_name(err: &reqwest::Error) -> &'static str {
    let mut source: Option<&(dyn std::error::Error + 'static)> = Some(err);
    while let Some(cause) = source {
        if cause.to_string() == "dns error" {
            return "ERR_NAME_NOT_RESOLVED";
        }
        if let Some(mut err) = cause.downcast_ref::<io::Error>() {
            // An error of the TLS layer comes wrapped in `io::Error`s, which do not name what
            // they hold as their source.
            while let Some(inner) = err.get_ref().and_then(|e| e.downcast_ref::<io::Error>()) {
                err = inner;
            }
            if let Some(tls) = err.get_ref().and_then(|e| e.downcast_ref::<rustls::Error>()) {
                return tls_error_name(tls);
            }
            if let Some(name) = io_error_name(err.kind()) {
                return name;
            }
        }
        if let Some(err) = cause.downcast_ref::<hyper::Error>() {
            if err.is_incomplete_message() {
                return CLOSED_EARLY;
            }
            if err.is_parse() {
                return "ERR_INVALID_HTTP_RESPONSE";
            }
        }
        source = cause.source();
    }
    "ERR_FAILED"
}

fn io_error_name(kind: io::ErrorKind) -> Option<&'static str> {
    Some(match kind {
        io::ErrorKind::ConnectionRefused => "ERR_CONNECTION_REFUSED",
        io::ErrorKind::ConnectionReset | io::ErrorKind::BrokenPipe => "ERR_CONNECTION_RESET",
        io::ErrorKind::ConnectionAborted => "ERR_CONNECTION_ABORTED",
        io::ErrorKind::TimedOut => "ERR_CONNECTION_TIMED_OUT",
        io::ErrorKind::UnexpectedEof => CLOSED_EARLY,
        io::ErrorKind::HostUnreachable => "ERR_ADDRESS_UNREACHABLE",
        io::ErrorKind::NetworkUnreachable => "ERR_INTERNET_DISCONNECTED",
        _ => return None,
    })
}

fn tls_error_name(err: &rustls::Error) -> &'static str {
    use rustls::CertificateError as Cert;
    let rustls::Error::InvalidCertificate(cert) = err else {
        return "ERR_SSL_PROTOCOL_ERROR";
    };
    match cert {
        Cert::Expired | Cert::ExpiredContext { .. } | Cert::NotValidYet | Cert::NotValidYetContext { .. } => {
            "ERR_CERT_DATE_INVALID"
        }
        Cert::NotValidForName | Cert::NotValidForNameContext { .. } => "ERR_CERT_COMMON_NAME_INVALID",
        Cert::Revoked => "ERR_CERT_REVOKED",
        Cert::BadEncoding | Cert::BadSignature => "ERR_CERT_INVALID",
        // `Other`: a self-signed certificate that is also marked as an authority's.
        _ => "ERR_CERT_AUTHORITY_INVALID",
    }
}

/// The decoders for a response, in the order they apply; or the error it is refused with.
pub(super) fn decoders(request: &HeaderMap, response: &HeaderMap) -> Result<Vec<Decoder>, OpError> {
    let list = |headers: &HeaderMap, name| -> Vec<String> {
        let values = headers.get_all(name).iter().filter_map(|v| v.to_str().ok());
        let tokens = values.flat_map(|v| v.split(','));
        // `gzip;q=0.5` names gzip.
        let names = tokens.map(|t| t.split(';').next().unwrap_or("").trim().to_ascii_lowercase());
        names.filter(|t| !t.is_empty() && t != "identity").collect()
    };
    let accepted = list(request, ACCEPT_ENCODING);
    let mut decoders = Vec::new();
    for encoding in list(response, CONTENT_ENCODING).iter().rev() {
        let (name, decoder) = match encoding.as_str() {
            "gzip" | "x-gzip" => ("gzip", Some(Decoder::gzip())),
            "deflate" => ("deflate", Some(Decoder::deflate())),
            "br" => ("br", Some(Decoder::brotli())),
            // Known to Chromium, but never asked for here.
            "zstd" => ("zstd", None),
            _ => return Ok(Vec::new()),
        };
        let is_accepted = accepted.iter().any(|a| a == name || a == "*");
        match decoder {
            Some(decoder) if is_accepted => decoders.push(decoder),
            _ => return Err(net_error("ERR_CONTENT_DECODING_FAILED")),
        }
    }
    Ok(decoders)
}

type Brotli = BrotliState<HeapAlloc<u8>, HeapAlloc<u32>, HeapAlloc<HuffmanCode>>;

/// One content encoding being undone, and the encoded data still to decode.
pub(super) struct Decoder {
    format: Format,
    input: Bytes,
}

enum Format {
    /// gzip, still in its header: what has come of it.
    Gzip(Vec<u8>),
    /// `deflate`, before its first two bytes tell zlib's format from a bare deflate stream.
    Deflate(Vec<u8>),
    Inflate(Decompress),
    Brotli(Box<Brotli>),
    /// At its end; the rest is ignored.
    Done,
}

fn corrupt() -> io::Error {
    io::Error::other("net::ERR_CONTENT_DECODING_FAILED")
}

impl Decoder {
    fn new(format: Format) -> Decoder {
        Decoder { format, input: Bytes::new() }
    }

    fn gzip() -> Decoder {
        Decoder::new(Format::Gzip(Vec::new()))
    }

    fn deflate() -> Decoder {
        Decoder::new(Format::Deflate(Vec::new()))
    }

    fn brotli() -> Decoder {
        let state = BrotliState::new(HeapAlloc::new(0), HeapAlloc::new(0), HeapAlloc::new(HuffmanCode::default()));
        Decoder::new(Format::Brotli(Box::new(state)))
    }

    /// The next piece of the output, at most [`OUTPUT_STEP`]. An empty one means that all of
    /// `input` is used up and nothing more comes of it.
    fn step(&mut self) -> io::Result<Vec<u8>> {
        loop {
            match &mut self.format {
                Format::Gzip(header) => {
                    header.extend_from_slice(&std::mem::take(&mut self.input));
                    let Some(length) = gzip_header_length(header)? else {
                        return Ok(Vec::new());
                    };
                    self.input = header.split_off(length).into();
                    self.format = Format::Inflate(Decompress::new(false));
                }
                Format::Deflate(start) => {
                    start.extend_from_slice(&std::mem::take(&mut self.input));
                    let [first, second, ..] = start[..] else {
                        return Ok(Vec::new());
                    };
                    let is_zlib = first & 0x0f == 8 && u16::from_be_bytes([first, second]) % 31 == 0;
                    self.input = std::mem::take(start).into();
                    self.format = Format::Inflate(Decompress::new(is_zlib));
                }
                Format::Inflate(inflate) => {
                    let (output, done) = inflate_step(inflate, &mut self.input)?;
                    if done {
                        self.format = Format::Done;
                    }
                    return Ok(output);
                }
                Format::Brotli(state) => {
                    let (output, done) = brotli_step(state, &mut self.input)?;
                    if done {
                        self.format = Format::Done;
                    }
                    return Ok(output);
                }
                Format::Done => {
                    self.input.clear();
                    return Ok(Vec::new());
                }
            }
        }
    }
}

/// The next piece of what `chunk` decodes to, through `decoders` in turn. Each is given more only
/// once it has nothing left to say, so none holds more than one piece. An empty one means that
/// all of `chunk` is used up.
fn decode(decoders: &mut [Decoder], chunk: &mut Bytes) -> io::Result<Bytes> {
    let Some((last, before)) = decoders.split_last_mut() else {
        return Ok(chunk.split_to(chunk.len().min(OUTPUT_STEP)));
    };
    loop {
        let output = last.step()?;
        if !output.is_empty() {
            return Ok(output.into());
        }
        last.input = decode(before, chunk)?;
        if last.input.is_empty() {
            return Ok(Bytes::new());
        }
    }
}

/// The length of the gzip header `data` starts with, or `None` if it goes on.
fn gzip_header_length(data: &[u8]) -> io::Result<Option<usize>> {
    const MAGIC: [u8; 3] = [0x1f, 0x8b, 8];
    let known = data.len().min(MAGIC.len());
    if data[..known] != MAGIC[..known] {
        return Err(corrupt());
    }
    let Some(&flags) = data.get(3) else {
        return Ok(None);
    };
    let mut at = 10;
    if flags & 4 != 0 {
        let Some(&[low, high]) = data.get(at..at + 2) else {
            return Ok(None);
        };
        at += 2 + usize::from(u16::from_le_bytes([low, high]));
    }
    // The file's name, then a comment, each up to a zero.
    for flag in [8, 16] {
        if flags & flag != 0 {
            let Some(end) = data.get(at..).and_then(|rest| rest.iter().position(|b| *b == 0)) else {
                return Ok(None);
            };
            at += end + 1;
        }
    }
    if flags & 2 != 0 {
        at += 2;
    }
    Ok((data.len() >= at).then_some(at))
}

/// Some output, and whether the stream has ended.
fn inflate_step(inflate: &mut Decompress, input: &mut Bytes) -> io::Result<(Vec<u8>, bool)> {
    let mut output = vec![0; OUTPUT_STEP];
    loop {
        let (read, written) = (inflate.total_in(), inflate.total_out());
        let status = inflate.decompress(input, &mut output, FlushDecompress::None).map_err(|_| corrupt())?;
        let read = (inflate.total_in() - read) as usize;
        let written = (inflate.total_out() - written) as usize;
        input.advance(read);
        let done = status == Status::StreamEnd;
        if done || written > 0 || read == 0 {
            output.truncate(written);
            return Ok((output, done));
        }
    }
}

/// Some output, and whether the stream has ended.
fn brotli_step(state: &mut Brotli, input: &mut Bytes) -> io::Result<(Vec<u8>, bool)> {
    let mut output = vec![0; OUTPUT_STEP];
    let (mut left, mut read, mut total) = (input.len(), 0, 0);
    let (mut room, mut written) = (output.len(), 0);
    let result = BrotliDecompressStream(&mut left, &mut read, input, &mut room, &mut written, &mut output, &mut total, state);
    input.advance(read);
    output.truncate(written);
    match result {
        BrotliResult::NeedsMoreInput | BrotliResult::NeedsMoreOutput => Ok((output, false)),
        BrotliResult::ResultSuccess => Ok((output, true)),
        BrotliResult::ResultFailure => Err(corrupt()),
    }
}

/// A response's body, decoded as it is read. Its errors' texts are Chromium's names.
pub(super) struct Body<S> {
    stream: Pin<Box<S>>,
    decoders: Vec<Decoder>,
    /// What is left of the last chunk.
    chunk: Bytes,
    has_length: bool,
}

impl<S> Body<S> {
    /// `has_length`: whether the head told the body's length.
    pub(super) fn new(stream: S, decoders: Vec<Decoder>, has_length: bool) -> Body<S> {
        Body { stream: Box::pin(stream), decoders, chunk: Bytes::new(), has_length }
    }

    fn error(&self, err: &reqwest::Error) -> io::Error {
        let name = match error_name(err) {
            CLOSED_EARLY if self.has_length => "ERR_CONTENT_LENGTH_MISMATCH",
            CLOSED_EARLY => "ERR_INCOMPLETE_CHUNKED_ENCODING",
            name => name,
        };
        io::Error::other(format!("net::{name}"))
    }
}

impl<S: Stream<Item = reqwest::Result<Bytes>>> Stream for Body<S> {
    type Item = io::Result<Bytes>;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<io::Result<Bytes>>> {
        loop {
            let body = &mut *self;
            let data = decode(&mut body.decoders, &mut body.chunk)?;
            if !data.is_empty() {
                return Poll::Ready(Some(Ok(data)));
            }
            match self.stream.as_mut().poll_next(cx) {
                Poll::Ready(Some(Ok(chunk))) => self.chunk = chunk,
                Poll::Ready(Some(Err(err))) => return Poll::Ready(Some(Err(self.error(&err)))),
                Poll::Ready(None) => return Poll::Ready(None),
                Poll::Pending => return Poll::Pending,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::write::{DeflateEncoder, GzEncoder, ZlibEncoder};
    use flate2::{Compression, GzBuilder};
    use std::io::Write;

    fn text() -> Vec<u8> {
        (0..20_000u32).flat_map(|n| n.to_string().into_bytes()).collect()
    }

    fn decoders_for(accept: &str, encoding: &str) -> Result<usize, OpError> {
        let headers = |name, value: &str| HeaderMap::from_iter([(name, value.parse().unwrap())]);
        decoders(&headers(ACCEPT_ENCODING, accept), &headers(CONTENT_ENCODING, encoding)).map(|d| d.len())
    }

    /// Decodes `data`, coming in pieces of `size` bytes.
    fn decode_all(mut decoders: Vec<Decoder>, data: &[u8], size: usize) -> io::Result<Vec<u8>> {
        let mut out = Vec::new();
        for piece in data.chunks(size) {
            let mut chunk = Bytes::copy_from_slice(piece);
            loop {
                let output = decode(&mut decoders, &mut chunk)?;
                if output.is_empty() {
                    break;
                }
                assert!(output.len() <= OUTPUT_STEP, "{} bytes at once", output.len());
                out.extend_from_slice(&output);
            }
            assert!(chunk.is_empty());
        }
        Ok(out)
    }

    fn brotli(data: &[u8]) -> Vec<u8> {
        let mut encoded = Vec::new();
        brotli::BrotliCompress(&mut &*data, &mut encoded, &Default::default()).unwrap();
        encoded
    }

    fn gzip(data: &[u8]) -> Vec<u8> {
        let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(data).unwrap();
        encoder.finish().unwrap()
    }

    #[test]
    fn every_format_decodes_whatever_the_pieces() {
        let text = text();
        let mut gzip = GzBuilder::new().extra(vec![1, 2, 3]).filename("a name").comment("a comment").write(Vec::new(), Compression::default());
        gzip.write_all(&text).unwrap();
        let mut zlib = ZlibEncoder::new(Vec::new(), Compression::default());
        zlib.write_all(&text).unwrap();
        let mut raw = DeflateEncoder::new(Vec::new(), Compression::default());
        raw.write_all(&text).unwrap();
        let br = brotli(&text);
        let (gzip, zlib, raw) = (gzip.finish().unwrap(), zlib.finish().unwrap(), raw.finish().unwrap());
        for size in [1, 7, 4096, usize::MAX] {
            assert!(decode_all(vec![Decoder::gzip()], &gzip, size).unwrap() == text, "gzip by {size}");
            assert!(decode_all(vec![Decoder::deflate()], &zlib, size).unwrap() == text, "zlib by {size}");
            assert!(decode_all(vec![Decoder::deflate()], &raw, size).unwrap() == text, "deflate by {size}");
            assert!(decode_all(vec![Decoder::brotli()], &br, size).unwrap() == text, "br by {size}");
        }
    }

    /// Each step gives a little (`decode_all` checks it), one encoding on another included.
    #[test]
    fn a_very_compressible_body_comes_in_small_pieces() {
        let zeros = vec![0; 8 * 1024 * 1024];
        let (br, gz) = (brotli(&zeros), gzip(&zeros));
        for size in [100, usize::MAX] {
            assert!(decode_all(vec![Decoder::brotli()], &br, size).unwrap() == zeros, "br by {size}");
            assert!(decode_all(vec![Decoder::gzip()], &gz, size).unwrap() == zeros, "gzip by {size}");
            let both = decode_all(vec![Decoder::gzip(), Decoder::brotli()], &gzip(&br), size);
            assert!(both.unwrap() == zeros, "br, gzip by {size}");
            let both = decode_all(vec![Decoder::brotli(), Decoder::gzip()], &brotli(&gz), size);
            assert!(both.unwrap() == zeros, "gzip, br by {size}");
        }
    }

    #[test]
    fn what_follows_is_ignored_and_a_cut_stream_gives_its_start() {
        let text = text();
        let mut gzip = gzip(&text);
        let start = decode_all(vec![Decoder::gzip()], &gzip[..gzip.len() / 2], 100).unwrap();
        assert!(start.len() > text.len() / 4 && text.starts_with(&start));
        gzip.extend_from_slice(b"and more");
        assert!(decode_all(vec![Decoder::gzip()], &gzip, 100).unwrap() == text);
    }

    #[test]
    fn what_is_not_encoded_is_an_error() {
        for decoder in [Decoder::gzip(), Decoder::deflate(), Decoder::brotli()] {
            let err = decode_all(vec![decoder], &b"plain text, plainly".repeat(100), 4096).unwrap_err();
            assert_eq!(err.to_string(), "net::ERR_CONTENT_DECODING_FAILED");
        }
    }

    #[test]
    fn encodings_are_matched_with_what_was_accepted() {
        let all = "gzip, deflate, br";
        assert_eq!(decoders_for(all, "GZIP"), Ok(1));
        assert_eq!(decoders_for(all, "x-gzip"), Ok(1));
        assert_eq!(decoders_for(all, "gzip, br"), Ok(2));
        assert_eq!(decoders_for("*", "br"), Ok(1));
        assert_eq!(decoders_for(all, "identity"), Ok(0));
        // One unknown encoding, and nothing is decoded.
        assert_eq!(decoders_for(all, "gzip, other"), Ok(0));
        let refused = Err(net_error("ERR_CONTENT_DECODING_FAILED"));
        assert_eq!(decoders_for("identity", "gzip"), refused);
        assert_eq!(decoders_for("gzip", "br"), refused);
        assert_eq!(decoders_for(all, "zstd"), refused);
    }
}
