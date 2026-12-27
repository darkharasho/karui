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
use bytes::Bytes;
use flate2::{Decompress, FlushDecompress, Status};
use futures_core::Stream;
use reqwest::header::{HeaderMap, ACCEPT_ENCODING, CONTENT_ENCODING};

use super::OpError;

/// The most encoded bytes decoded in one go. It bounds what a chunk of a very compressible body
/// takes in memory (deflate makes at most about 1000 bytes of one).
const DECODE_STEP: usize = 4096;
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
            "gzip" | "x-gzip" => ("gzip", Some(Decoder::Gzip(Vec::new()))),
            "deflate" => ("deflate", Some(Decoder::Deflate(Vec::new()))),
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

/// One content encoding being undone.
pub(super) enum Decoder {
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
    fn brotli() -> Decoder {
        let state = BrotliState::new(HeapAlloc::new(0), HeapAlloc::new(0), HeapAlloc::new(HuffmanCode::default()));
        Decoder::Brotli(Box::new(state))
    }

    /// Decodes `input`, giving all the output there is so far.
    fn feed(&mut self, input: &[u8]) -> io::Result<Vec<u8>> {
        match self {
            Decoder::Gzip(header) => {
                header.extend_from_slice(input);
                let Some(length) = gzip_header_length(header)? else {
                    return Ok(Vec::new());
                };
                let rest = header.split_off(length);
                *self = Decoder::Inflate(Decompress::new(false));
                self.feed(&rest)
            }
            Decoder::Deflate(start) => {
                start.extend_from_slice(input);
                let [first, second, ..] = start[..] else {
                    return Ok(Vec::new());
                };
                let is_zlib = first & 0x0f == 8 && u16::from_be_bytes([first, second]) % 31 == 0;
                let start = std::mem::take(start);
                *self = Decoder::Inflate(Decompress::new(is_zlib));
                self.feed(&start)
            }
            Decoder::Inflate(inflate) => {
                let (output, done) = run_inflate(inflate, input)?;
                if done {
                    *self = Decoder::Done;
                }
                Ok(output)
            }
            Decoder::Brotli(state) => {
                let (output, done) = run_brotli(state, input)?;
                if done {
                    *self = Decoder::Done;
                }
                Ok(output)
            }
            Decoder::Done => Ok(Vec::new()),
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

/// The output, and whether the stream has ended.
fn run_inflate(inflate: &mut Decompress, mut input: &[u8]) -> io::Result<(Vec<u8>, bool)> {
    let mut output = Vec::new();
    let mut buffer = vec![0; OUTPUT_STEP];
    loop {
        let (read, written) = (inflate.total_in(), inflate.total_out());
        let status = inflate.decompress(input, &mut buffer, FlushDecompress::None).map_err(|_| corrupt())?;
        let read = (inflate.total_in() - read) as usize;
        let written = (inflate.total_out() - written) as usize;
        input = &input[read..];
        output.extend_from_slice(&buffer[..written]);
        if status == Status::StreamEnd {
            return Ok((output, true));
        }
        if read == 0 && written == 0 {
            return Ok((output, false));
        }
    }
}

fn run_brotli(state: &mut Brotli, input: &[u8]) -> io::Result<(Vec<u8>, bool)> {
    let mut output = Vec::new();
    let mut buffer = vec![0; OUTPUT_STEP];
    let (mut left, mut offset, mut total) = (input.len(), 0, 0);
    loop {
        let (mut room, mut written) = (buffer.len(), 0);
        let result = BrotliDecompressStream(&mut left, &mut offset, input, &mut room, &mut written, &mut buffer, &mut total, state);
        output.extend_from_slice(&buffer[..written]);
        match result {
            BrotliResult::NeedsMoreOutput => {}
            BrotliResult::NeedsMoreInput => return Ok((output, false)),
            BrotliResult::ResultSuccess => return Ok((output, true)),
            BrotliResult::ResultFailure => return Err(corrupt()),
        }
    }
}

/// A response's body, decoded as it is read. Its errors' texts are Chromium's names.
pub(super) struct Body<S> {
    pub(super) stream: Pin<Box<S>>,
    pub(super) decoders: Vec<Decoder>,
    /// What is left to decode of the last chunk.
    pub(super) chunk: Bytes,
    /// Whether the head told the body's length.
    pub(super) has_length: bool,
}

impl<S> Body<S> {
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
            if !self.chunk.is_empty() {
                let step = self.chunk.len().min(DECODE_STEP);
                let mut data = self.chunk.split_to(step).to_vec();
                for decoder in &mut self.decoders {
                    data = decoder.feed(&data)?;
                }
                if !data.is_empty() {
                    return Poll::Ready(Some(Ok(data.into())));
                }
                continue;
            }
            match self.stream.as_mut().poll_next(cx) {
                Poll::Ready(Some(Ok(chunk))) if self.decoders.is_empty() => return Poll::Ready(Some(Ok(chunk))),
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

    /// Feeds `data` in pieces of `size` bytes.
    fn decode(mut decoder: Decoder, data: &[u8], size: usize) -> io::Result<Vec<u8>> {
        let mut out = Vec::new();
        for piece in data.chunks(size) {
            out.extend(decoder.feed(piece)?);
        }
        Ok(out)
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
        let mut br = Vec::new();
        brotli::BrotliCompress(&mut text.as_slice(), &mut br, &Default::default()).unwrap();
        let (gzip, zlib, raw) = (gzip.finish().unwrap(), zlib.finish().unwrap(), raw.finish().unwrap());
        for size in [1, 7, 4096, usize::MAX] {
            assert!(decode(Decoder::Gzip(Vec::new()), &gzip, size).unwrap() == text, "gzip by {size}");
            assert!(decode(Decoder::Deflate(Vec::new()), &zlib, size).unwrap() == text, "zlib by {size}");
            assert!(decode(Decoder::Deflate(Vec::new()), &raw, size).unwrap() == text, "deflate by {size}");
            assert!(decode(Decoder::brotli(), &br, size).unwrap() == text, "br by {size}");
        }
    }

    #[test]
    fn what_follows_is_ignored_and_a_cut_stream_gives_its_start() {
        let text = text();
        let mut gzip = GzEncoder::new(Vec::new(), Compression::default());
        gzip.write_all(&text).unwrap();
        let mut gzip = gzip.finish().unwrap();
        let start = decode(Decoder::Gzip(Vec::new()), &gzip[..gzip.len() / 2], 100).unwrap();
        assert!(start.len() > text.len() / 4 && text.starts_with(&start));
        gzip.extend_from_slice(b"and more");
        assert!(decode(Decoder::Gzip(Vec::new()), &gzip, 100).unwrap() == text);
    }

    #[test]
    fn what_is_not_encoded_is_an_error() {
        for decoder in [Decoder::Gzip(Vec::new()), Decoder::Deflate(Vec::new()), Decoder::brotli()] {
            let err = decode(decoder, &b"plain text, plainly".repeat(100), 4096).unwrap_err();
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
