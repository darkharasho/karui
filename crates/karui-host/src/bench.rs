//! `karui --bench-report <url> --bench-t0 <unix ms>`: tells the bench when the first screen was
//! on screen. The Electron side of the same measurement is `bench/probe.js`.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// The first screen has at least this many images (the same count the Electron probe waits for).
pub const FIRST_SCREEN_IMGS: usize = 10;

/// Where the first-screen check stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FirstScreen {
    NotYet,
    /// The page has its images but the window has not been shown yet; check again once it is.
    WaitingForWindow(u32),
    Ready(u32),
}

/// `candidates` are `(web contents id, reachable Img count, window shown)`. A shown window with
/// enough images is `Ready`; one with enough images but no window yet is `WaitingForWindow`.
pub fn first_screen(candidates: &[(u32, usize, bool)]) -> FirstScreen {
    let full = || candidates.iter().filter(|(_, imgs, _)| *imgs >= FIRST_SCREEN_IMGS);
    if let Some((wc, _, _)) = full().find(|(_, _, shown)| *shown) {
        FirstScreen::Ready(*wc)
    } else if let Some((wc, _, _)) = full().next() {
        FirstScreen::WaitingForWindow(*wc)
    } else {
        FirstScreen::NotYet
    }
}

#[derive(Clone, Debug)]
pub struct BenchOptions {
    /// Where to POST the report: `http://127.0.0.1:<port>/<path>`.
    pub report_url: String,
    /// When the bench launched the app, in ms since the Unix epoch.
    pub t0_ms: u128,
    /// `--bench-drive`: after the first-screen report, scroll and type (see `bench_drive`) and post
    /// a second report.
    pub drive: Option<crate::bench_drive::DriveSpec>,
}

pub fn unix_ms() -> u128 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis())
}

/// The JSON the bench expects, the same shape the Electron probe posts.
pub fn report_body(since_launch_ms: u128, errors: usize) -> String {
    format!(r#"{{"engine":"karui","gridSinceLaunch":{since_launch_ms},"errors":{errors}}}"#)
}

/// The second report, after the drive: the probe's interactive shape.
pub fn interactive_body(result: &crate::bench_drive::DriveResult, errors: usize) -> String {
    serde_json::json!({
        "engine": "karui",
        "phase": "interactive",
        "driveStart": result.started_unix_ms as f64,
        "frameMs": result.frame_ms,
        "typeMs": result.type_ms,
        "errors": errors,
        "interactiveFail": result.fail,
        "windowActive": result.window_active,
        "frameProfile": result.profile,
        "typingTrace": result.typing_trace,
    })
    .to_string()
}

/// Splits `http://host:port/path` into (`host:port`, `/path`).
fn split_url(url: &str) -> Option<(&str, &str)> {
    let rest = url.strip_prefix("http://")?;
    Some(match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    })
}

/// POSTs `body` and waits for the answer. Plain HTTP over a socket: the report server is on
/// loopback, and the bench's own measurement should not pull in an HTTP client.
pub fn post_report(url: &str, body: &str) -> std::io::Result<()> {
    let bad = |m: &str| std::io::Error::new(std::io::ErrorKind::InvalidInput, m.to_string());
    let (host, path) = split_url(url).ok_or_else(|| bad("the report URL must be http://host:port/path"))?;
    let mut stream = TcpStream::connect(host)?;
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    write!(
        stream,
        "POST {path} HTTP/1.1\r\nHost: {host}\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )?;
    let mut answer = Vec::new();
    let _ = stream.read_to_end(&mut answer);
    Ok(())
}

/// Posts the report from its own thread, so the UI thread never waits on the socket.
pub fn post_report_in_background(url: String, body: String) {
    std::thread::spawn(move || {
        if let Err(err) = post_report(&url, &body) {
            eprintln!("karui: posting the bench report to {url}: {err}");
        }
    });
}
