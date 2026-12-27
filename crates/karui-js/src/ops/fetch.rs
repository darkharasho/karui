//! The HTTP half of `fetch` (`internal/web/fetch.js` is the rest), on reqwest with rustls.
//!
//! Ops:
//! - `fetchOpen()` returns the rid of a new response body: an `io.rs` stream with no reader yet.
//!   It exists before the request starts so that an abort can name it;
//! - `fetchStart({ rid, method, url, headers: [[k, v]], body?: Uint8Array, redirect })` sends the
//!   request and resolves, once the response head arrives, to
//!   `{ status, statusText, headers: [[k, v]], url, redirected, rid }`. `redirect` is `'follow'`
//!   (at most 20), `'manual'` or `'error'`. The body is then read with `ioRead(rid, n)`. A pending
//!   fetch keeps the process alive, as in Node. Network failures reject with the cause: a system
//!   error (`ECONNREFUSED`, `ENOTFOUND`...) when there is one, otherwise a plain message.
//!   `chromium: true` makes it a request of Chromium's network stack, for Electron's `net`
//!   (chromium.rs): no redirect is followed, the headers are given as they came, `statusText` is
//!   the server's, and failures, also those of `ioRead`, have messages like
//!   `net::ERR_CONNECTION_REFUSED`;
//! - `fetchAbort(rid)` closes the body, as `ioClose`, which also ends a pending `fetchStart`
//!   (it rejects with `ABORT_ERR`). An unknown rid is ignored, so aborting twice is harmless.
//!
//! The client sends no proxy and decodes gzip and brotli bodies, as Node's fetch does.

use std::cell::RefCell;
use std::future::{poll_fn, Future};
use std::io;
use std::pin::pin;
use std::rc::Rc;
use std::task::Poll;

use reqwest::redirect::Policy;

use super::chromium;
use super::io::{IoResource, StreamReader};
use super::{LocalBoxFuture, OpError, OpRegistry, OpState, OpValue};

pub(super) fn register(registry: &mut OpRegistry) {
    registry.sync("fetchOpen", fetch_open);
    registry.async_op("fetchStart", fetch_start);
    registry.sync("fetchAbort", fetch_abort);
}

/// How many redirects `'follow'` takes, as in the Fetch Standard.
const MAX_REDIRECTS: usize = 20;

#[derive(Clone, Copy)]
enum Redirect {
    Follow,
    Manual,
    Error,
    /// As `Manual`, and bodies are not decoded.
    Chromium,
}

/// The clients, one per redirect mode (reqwest sets the policy per client), made on first use.
/// They live in [`OpState`], so their pooled connections go with the runtime that drives them.
#[derive(Default)]
pub(crate) struct Clients([Option<reqwest::Client>; 4]);

impl Clients {
    fn get(&mut self, mode: Redirect) -> Result<reqwest::Client, OpError> {
        let slot = &mut self.0[mode as usize];
        if let Some(client) = slot {
            return Ok(client.clone());
        }
        let policy = match mode {
            Redirect::Follow => Policy::limited(MAX_REDIRECTS),
            Redirect::Manual | Redirect::Chromium => Policy::none(),
            Redirect::Error => Policy::custom(|attempt| attempt.error("unexpected redirect")),
        };
        let decode = !matches!(mode, Redirect::Chromium);
        let client = reqwest::Client::builder()
            .redirect(policy)
            .no_proxy()
            .gzip(decode)
            .brotli(decode)
            .build()
            .map_err(|e| OpError {
                message: error_text(&e),
                ..OpError::default()
            })?;
        Ok(slot.insert(client).clone())
    }
}

fn fetch_open(state: &mut OpState, _: Vec<OpValue>) -> Result<OpValue, OpError> {
    Ok(OpValue::Number(
        state.resources.add(IoResource::pending()).into(),
    ))
}

fn fetch_abort(state: &mut OpState, args: Vec<OpValue>) -> Result<OpValue, OpError> {
    super::io::close(state, &args);
    Ok(OpValue::Undefined)
}

fn invalid(message: impl Into<String>) -> OpError {
    OpError::with_code("ERR_INVALID_ARG_VALUE", message)
}

/// A request as JS describes it.
struct Request {
    rid: u32,
    method: reqwest::Method,
    url: reqwest::Url,
    headers: Vec<(String, String)>,
    body: Option<Vec<u8>>,
    redirect: Redirect,
}

fn parse_request(args: Vec<OpValue>) -> Result<Request, OpError> {
    let Some(OpValue::Object(fields)) = args.into_iter().next() else {
        return Err(invalid("fetchStart needs a request object"));
    };
    let (mut rid, mut method, mut url, mut headers, mut body, mut redirect) =
        (None, None, None, Vec::new(), None, Redirect::Follow);
    for (key, value) in fields {
        match (key.as_str(), value) {
            ("rid", OpValue::Number(n)) if n >= 1.0 && n <= u32::MAX as f64 => rid = Some(n as u32),
            ("method", OpValue::String(m)) => {
                method = Some(
                    reqwest::Method::from_bytes(m.as_bytes())
                        .map_err(|_| invalid(format!("invalid method {m:?}")))?,
                )
            }
            ("url", OpValue::String(u)) => {
                url = Some(reqwest::Url::parse(&u).map_err(|e| invalid(format!("{u}: {e}")))?)
            }
            ("headers", OpValue::Array(pairs)) => {
                for pair in pairs {
                    match pair {
                        OpValue::Array(kv) => match <[OpValue; 2]>::try_from(kv) {
                            Ok([OpValue::String(k), OpValue::String(v)]) => headers.push((k, v)),
                            _ => return Err(invalid("a header is not a [name, value] pair")),
                        },
                        _ => return Err(invalid("a header is not a [name, value] pair")),
                    }
                }
            }
            ("body", OpValue::Bytes(b)) => body = Some(b),
            ("body", OpValue::Undefined | OpValue::Null) => {}
            ("redirect", OpValue::String(r)) => {
                redirect = match r.as_str() {
                    "follow" => Redirect::Follow,
                    "manual" => Redirect::Manual,
                    "error" => Redirect::Error,
                    _ => return Err(invalid(format!("invalid redirect mode {r:?}"))),
                }
            }
            ("chromium", OpValue::Bool(true)) => redirect = Redirect::Chromium,
            (key, _) => return Err(invalid(format!("bad request field {key:?}"))),
        }
    }
    Ok(Request {
        rid: rid.ok_or_else(|| invalid("fetchStart needs the rid from fetchOpen"))?,
        method: method.unwrap_or(reqwest::Method::GET),
        url: url.ok_or_else(|| invalid("fetchStart needs a url"))?,
        headers,
        body,
        redirect,
    })
}

fn fetch_start(
    state: Rc<RefCell<OpState>>,
    args: Vec<OpValue>,
) -> LocalBoxFuture<'static, Result<OpValue, OpError>> {
    let started = (|| -> Result<_, OpError> {
        let request = parse_request(args)?;
        let mut st = state.borrow_mut();
        let body = st
            .resources
            .get::<IoResource>(request.rid)
            .cloned()
            .ok_or_else(|| OpError::sys("EBADF", "fetch"))?;
        let client = st.fetch_clients.get(request.redirect)?;
        let mut builder = client.request(request.method, request.url.clone());
        for (name, value) in &request.headers {
            builder = builder.header(name.as_str(), value.as_str());
        }
        if let Some(bytes) = request.body {
            builder = builder.body(bytes);
        }
        // Builder errors (a bad header) surface when it is built.
        let is_chromium = matches!(request.redirect, Redirect::Chromium);
        let built = builder.build().map_err(|e| failure(&e, is_chromium))?;
        Ok((client, built, body, request.rid, request.url, is_chromium))
    })();
    Box::pin(async move {
        let (client, built, body, rid, requested, is_chromium) = started?;
        let request_headers = is_chromium.then(|| built.headers().clone());
        let aborted = || OpError::with_code("ABORT_ERR", "The operation was aborted");
        let response = {
            let mut send = pin!(client.execute(built));
            let mut closed = pin!(body.closed());
            poll_fn(|cx| {
                if closed.as_mut().poll(cx).is_ready() {
                    return Poll::Ready(Err(aborted()));
                }
                send.as_mut()
                    .poll(cx)
                    .map(|r| r.map_err(|e| failure(&e, is_chromium)))
            })
            .await?
        };
        if body.is_closed() {
            return Err(aborted());
        }
        let status = response.status();
        let headers = response
            .headers()
            .iter()
            .map(|(name, value)| {
                OpValue::Array(vec![
                    OpValue::String(name.as_str().to_owned()),
                    OpValue::String(super::latin1(value.as_bytes())),
                ])
            })
            .collect();
        let url = response.url().clone();
        let redirected = url != requested;
        let reason = response.extensions().get::<hyper::ext::ReasonPhrase>();
        let status_text = match reason {
            Some(reason) if is_chromium => super::latin1(reason.as_bytes()),
            _ => status.canonical_reason().unwrap_or("").to_owned(),
        };
        if let Some(request_headers) = request_headers {
            let decoders = chromium::decoders(&request_headers, response.headers())?;
            let has_length = response.headers().contains_key(reqwest::header::CONTENT_LENGTH);
            let stream = Box::pin(response.bytes_stream());
            let decoded = chromium::Body { stream, decoders, chunk: bytes::Bytes::new(), has_length };
            body.set_reader(StreamReader::new(decoded, |e| e));
        } else {
            body.set_reader(StreamReader::new(response.bytes_stream(), |e| {
                io::Error::other(error_text(&e))
            }));
        }
        Ok(OpValue::Object(vec![
            ("status".into(), OpValue::Number(status.as_u16().into())),
            (
                "statusText".into(),
                OpValue::String(status_text),
            ),
            ("headers".into(), OpValue::Array(headers)),
            ("url".into(), OpValue::String(url.into())),
            ("redirected".into(), OpValue::Bool(redirected)),
            ("rid".into(), OpValue::Number(rid.into())),
        ]))
    })
}

fn failure(err: &reqwest::Error, is_chromium: bool) -> OpError {
    if is_chromium {
        return chromium::net_error(chromium::error_name(err));
    }
    network_error(err)
}

/// `err` and its causes, `outer: inner: ...`.
pub(super) fn error_text(err: &(dyn std::error::Error + 'static)) -> String {
    let mut text = err.to_string();
    let mut source = err.source();
    while let Some(cause) = source {
        let more = cause.to_string();
        if !text.contains(&more) {
            text.push_str(": ");
            text.push_str(&more);
        }
        source = cause.source();
    }
    text
}

/// The cause of a failed fetch: a system error when the failure was one, as Node's
/// `connect ECONNREFUSED` or `getaddrinfo ENOTFOUND`; otherwise the error's text.
fn network_error(err: &reqwest::Error) -> OpError {
    let mut source: Option<&(dyn std::error::Error + 'static)> = Some(err);
    while let Some(cause) = source {
        if cause.to_string() == "dns error" {
            let mut error = OpError::sys("ENOTFOUND", "getaddrinfo");
            error.message = error_text(err);
            return error;
        }
        if let Some(io_err) = cause.downcast_ref::<io::Error>() {
            if io_err.raw_os_error().is_some() || io_err.kind() != io::ErrorKind::Other {
                return OpError::from_io(io_err, "connect", None);
            }
        }
        source = cause.source();
    }
    OpError {
        message: error_text(err),
        ..OpError::default()
    }
}
