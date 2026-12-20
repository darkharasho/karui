//! A local HTTP/1.1 server for fetch's tests. `start()` runs it on a thread of its own, on
//! 127.0.0.1 at a free port, and returns its base URL (`http://127.0.0.1:<port>`), which the JS
//! tests get as `RUSTRON_TEST_HTTP`.
//!
//! Routes:
//! - `GET /text`: `hello from the fixture`, with `x-fixture: yes`;
//! - `POST /echo`: JSON `{ method, contentType, custom, body }`, `body` being the request's JSON;
//! - `/missing`: 404 `no such page`;
//! - `/redirect`: 302 to `/text`;
//! - `/gzip`: `compressed hello`, gzip-encoded;
//! - `/cookies`: two `set-cookie` headers;
//! - `/chunks`: `one`, `two` and `three` as separate chunks 100 ms apart;
//! - `/slow`: answers only after 30 s (for aborts);
//! - `/big`: 16 MiB in 64 KiB chunks, more than loopback sockets buffer, so a client that does not
//!   read it holds the connection. It counts as open from the request until the body is all
//!   sent or the client drops the connection;
//! - `/open-big`: how many `/big` responses are open;
//! - `/closed-port`: a port on 127.0.0.1 that nothing listens on (one the OS gave a listener that
//!   was then closed).

use std::convert::Infallible;
use std::io::Write as _;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use http_body_util::{BodyExt, Channel, Full};
use hyper::body::{Bytes, Incoming};
use hyper::header::{HeaderValue, CONTENT_ENCODING, CONTENT_TYPE, LOCATION, SET_COOKIE};
use hyper::{Request, Response, StatusCode};
use hyper_util::rt::TokioIo;

type Body = http_body_util::combinators::BoxBody<Bytes, Infallible>;

fn full(bytes: impl Into<Bytes>) -> Body {
    Full::new(bytes.into()).boxed()
}

fn with_status(status: StatusCode, body: &'static str) -> Response<Body> {
    let mut response = Response::new(full(body));
    *response.status_mut() = status;
    response
}

fn json_string(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// `/big` responses still sending.
static OPEN_BIG: AtomicUsize = AtomicUsize::new(0);

async fn handle(
    request: Request<Incoming>,
    closed_port: u16,
) -> Result<Response<Body>, Infallible> {
    let path = request.uri().path().to_owned();
    let response = match path.as_str() {
        "/text" => {
            let mut response = Response::new(full("hello from the fixture"));
            let headers = response.headers_mut();
            headers.insert(
                CONTENT_TYPE,
                HeaderValue::from_static("text/plain; charset=utf-8"),
            );
            headers.insert("x-fixture", HeaderValue::from_static("yes"));
            response
        }
        "/echo" => {
            let header = |name: &str| {
                request
                    .headers()
                    .get(name)
                    .and_then(|v| v.to_str().ok())
                    .map(json_string)
                    .unwrap_or_else(|| "null".into())
            };
            let method = json_string(request.method().as_str());
            let content_type = header("content-type");
            let custom = header("x-custom");
            let body = request.into_body().collect().await.unwrap().to_bytes();
            let body = String::from_utf8_lossy(&body);
            let json = format!(
                "{{\"method\":{method},\"contentType\":{content_type},\"custom\":{custom},\"body\":{body}}}"
            );
            let mut response = Response::new(full(json));
            response
                .headers_mut()
                .insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
            response
        }
        "/redirect" => {
            let mut response = with_status(StatusCode::FOUND, "");
            response
                .headers_mut()
                .insert(LOCATION, HeaderValue::from_static("/text"));
            response
        }
        "/gzip" => {
            let mut encoder =
                flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
            encoder.write_all(b"compressed hello").unwrap();
            let mut response = Response::new(full(encoder.finish().unwrap()));
            response
                .headers_mut()
                .insert(CONTENT_ENCODING, HeaderValue::from_static("gzip"));
            response
        }
        "/cookies" => {
            let mut response = Response::new(full("cookies"));
            let headers = response.headers_mut();
            headers.append(SET_COOKIE, HeaderValue::from_static("a=1; Path=/"));
            headers.append(SET_COOKIE, HeaderValue::from_static("b=2"));
            response
        }
        "/big" => {
            OPEN_BIG.fetch_add(1, Ordering::SeqCst);
            let (mut sender, body) = Channel::<Bytes, Infallible>::new(1);
            tokio::spawn(async move {
                let chunk = Bytes::from(vec![b'x'; 64 * 1024]);
                for _ in 0..256 {
                    if sender.send_data(chunk.clone()).await.is_err() {
                        break;
                    }
                }
                OPEN_BIG.fetch_sub(1, Ordering::SeqCst);
            });
            Response::new(body.boxed())
        }
        "/open-big" => Response::new(full(OPEN_BIG.load(Ordering::SeqCst).to_string())),
        "/chunks" => {
            let (mut sender, body) = Channel::<Bytes, Infallible>::new(1);
            tokio::spawn(async move {
                for (i, chunk) in ["one", "two", "three"].into_iter().enumerate() {
                    if i > 0 {
                        tokio::time::sleep(Duration::from_millis(100)).await;
                    }
                    if sender.send_data(Bytes::from(chunk)).await.is_err() {
                        return;
                    }
                }
            });
            Response::new(body.boxed())
        }
        "/closed-port" => Response::new(full(closed_port.to_string())),
        "/slow" => {
            tokio::time::sleep(Duration::from_secs(30)).await;
            Response::new(full("too late"))
        }
        _ => with_status(StatusCode::NOT_FOUND, "no such page"),
    };
    Ok(response)
}

/// Starts the server and returns its base URL.
pub fn start() -> String {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("binding the HTTP fixture");
    listener.set_nonblocking(true).unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let closed_port = std::net::TcpListener::bind("127.0.0.1:0")
        .and_then(|l| l.local_addr())
        .expect("finding a free port")
        .port();
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async move {
            let listener = tokio::net::TcpListener::from_std(listener).unwrap();
            loop {
                let Ok((socket, _)) = listener.accept().await else {
                    continue;
                };
                tokio::spawn(async move {
                    let _ = hyper::server::conn::http1::Builder::new()
                        .serve_connection(
                            TokioIo::new(socket),
                            hyper::service::service_fn(move |r| handle(r, closed_port)),
                        )
                        .await;
                });
            }
        });
    });
    url
}
