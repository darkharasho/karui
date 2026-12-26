//! The host-side image pipeline: fetch, decode, downscale to the laid-out size, and hand GPUI a
//! ready `RenderImage`. Memory is the spike's gate, so nothing is decoded at full size for longer
//! than the decode takes, and nothing is kept for a node that is gone or far out of view.
//!
//! - [`ImageLoader`] fetches on two worker threads (https with `ureq`, `data:` inline, the app's
//!   own schemes through the main process) and decodes there. The UI thread only gets finished
//!   [`ImageDone`]s.
//! - [`ImageState`] is a window's side: which node shows which decoded image, the cache, and the
//!   once-per-(node, src) `load`/`error` events. What bounds total decoded-image memory:
//!   a decoded image is at most (laid-out size x scale factor, rounded up to 32; a `cover` to 64
//!   on one side, and never larger than its source) pixels; only
//!   images of nodes within [`KEEP_MARGIN`] of the viewport are kept (lazy ones; others always);
//!   an image no node uses any more is dropped from the cache and from GPUI's atlas at once.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::io::Read as _;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context as _, bail};
use gpui::prelude::*;
use gpui::{
    AnyElement, Bounds, Hsla, ImageSource, ObjectFit, Pixels, RenderImage,
    Size, Window, point, px,
};
use image::imageops::FilterType;
use karui_tree::{Decl, NodeKind, Props};

use crate::commands::ProtocolPort;
use crate::events;
use crate::style_map::{base_refinement, paint};
use crate::svg::{svg_fingerprint, svg_markup, svg_markup_sized};
use crate::view::Builder;

/// Largest response body fetched (25 MB, as in sai-rs's `http.rs`).
const LIMIT: u64 = 25 * 1024 * 1024;
/// How long a worker waits for the main process to answer a protocol request.
const PROTOCOL_TIMEOUT: Duration = Duration::from_secs(30);
/// A `lazy` image is requested once it is this close (px) to the viewport.
pub const LAZY_MARGIN: f32 = 300.0;
/// A `lazy` image farther than this (px) from the viewport is released.
pub const KEEP_MARGIN: f32 = 600.0;
/// The size an image without a CSS size is decoded to (it fits in a square of this many pixels).
const INTRINSIC_PX: u32 = 256;
/// A coloured SVG is rasterised at most this many pixels on a side.
const SVG_MAX_PX: u32 = 512;

/// What to decode: a URL at a size (the laid-out size x scale factor, rounded up to a multiple of
/// 32 so small layout changes do not re-decode).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ImageKey {
    pub url: String,
    pub width_px: u32,
    pub height_px: u32,
    /// `object-fit: cover` (fill the size and crop) rather than contain (fit inside it).
    pub cover: bool,
    /// `object-position` in permille of the slack, [x, y]: where a cover crop is taken.
    pub position: [u16; 2],
    /// Fit within the size but never enlarge (a Markdown image keeps its own size up to the cap).
    pub shrink_only: bool,
}

impl ImageKey {
    /// `object-position: center`.
    pub const CENTER: [u16; 2] = [500, 500];

    /// The key form of a decl's `object-position` (percentages).
    pub fn position_of(pct: Option<[f32; 2]>) -> [u16; 2] {
        pct.map_or(Self::CENTER, |p| p.map(|v| (v.clamp(0.0, 100.0) * 10.0).round() as u16))
    }
}

#[derive(Debug)]
pub enum ImageDone {
    Ready(ImageKey, Arc<RenderImage>),
    Failed(ImageKey, String),
    /// No node wanted it by the time a worker got to it. Not a failure.
    Cancelled(ImageKey),
}

/// `v` pixels, rounded up to a multiple of 32 (at least 32).
fn round_up_32(v: f32) -> u32 {
    // The epsilon keeps float noise (160.00001 x 2) from tipping a key into the next step.
    (((v - 0.01).ceil().max(1.0) as u32) + 31) / 32 * 32
}

/// The decode size for a `cover` picture drawn at `width` x `height` device pixels: one side
/// rounded up to a multiple of 64 (so small layout changes do not re-decode) and the other
/// following the box's shape (up to a multiple of 8), so the crop taken at decode matches what
/// is drawn. Rounding both sides to 64 would cut a 2:3 cover to 3:5 and then crop it again.
fn cover_size(width: f32, height: f32) -> (u32, u32) {
    let up = |v: f32, step: u32| (((v - 0.01).ceil().max(1.0) as u32).div_ceil(step)) * step;
    let (cw, ch) = (up(width, 64), up(height, 64));
    if cw as f32 / width <= ch as f32 / height {
        (cw, up(height * cw as f32 / width, 8).min(ch))
    } else {
        (up(width * ch as f32 / height, 8).min(cw), ch)
    }
}

/// The decode size for a node laid out at `size` on a display with `scale` pixels per point.
pub fn target_size(size: Size<Pixels>, scale: f32) -> (u32, u32) {
    (
        round_up_32(f32::from(size.width) * scale),
        round_up_32(f32::from(size.height) * scale),
    )
}

/// Decodes PNG, JPEG, WebP or GIF (first frame) and resizes it to `target`: `cover` fills it and
/// crops the middle to exactly `target`; otherwise the image is scaled to fit within it. The
/// pixels come back as BGRA, which is what GPUI draws.
pub fn decode_to_render_image(
    bytes: &[u8],
    target: (u32, u32),
    cover: bool,
) -> anyhow::Result<RenderImage> {
    decode_to_render_image_at(bytes, target, cover, ImageKey::CENTER)
}

/// [`decode_to_render_image`] with a cover crop taken at `position` (permille of the slack,
/// as [`ImageKey::position`]) rather than the middle.
pub fn decode_to_render_image_at(
    bytes: &[u8],
    target: (u32, u32),
    cover: bool,
    position: [u16; 2],
) -> anyhow::Result<RenderImage> {
    decode_sized(bytes, target, cover, position, false)
}

/// Decodes `bytes` as `key` asks (see [`ImageKey`]).
pub fn decode_for_key(bytes: &[u8], key: &ImageKey) -> anyhow::Result<RenderImage> {
    decode_sized(bytes, (key.width_px, key.height_px), key.cover, key.position, key.shrink_only)
}

/// Largest image the host decodes: a small file declaring huge dimensions (a hostile README
/// image) fails at its header as an image error instead of allocating the `image` default 512 MB.
const MAX_DECODE_DIMENSION: u32 = 8192;
const MAX_DECODE_ALLOC: u64 = 128 * 1024 * 1024;

fn decode_limited(bytes: &[u8]) -> anyhow::Result<image::DynamicImage> {
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_DECODE_DIMENSION);
    limits.max_image_height = Some(MAX_DECODE_DIMENSION);
    limits.max_alloc = Some(MAX_DECODE_ALLOC);
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().context("decoding the image")?;
    reader.limits(limits);
    reader.decode().context("decoding the image")
}

/// [`decode_to_render_image_at`]; with `shrink_only`, an image that already fits within `target`
/// keeps its size.
fn decode_sized(
    bytes: &[u8],
    target: (u32, u32),
    cover: bool,
    position: [u16; 2],
    shrink_only: bool,
) -> anyhow::Result<RenderImage> {
    let decoded = decode_limited(bytes)?;
    let (mut width, mut height) = (target.0.max(1), target.1.max(1));
    if cover {
        // Never larger than the source: keep the shape, take the most the source has of it (the
        // GPU scales it up when drawing).
        let fit = (decoded.width() as f32 / width as f32).min(decoded.height() as f32 / height as f32);
        if fit < 1.0 {
            width = ((width as f32 * fit).round() as u32).clamp(1, decoded.width().max(1));
            height = ((height as f32 * fit).round() as u32).clamp(1, decoded.height().max(1));
        }
    }
    if shrink_only && !cover && decoded.width() <= width && decoded.height() <= height {
        return Ok(render_image(decoded));
    }
    let resized = if cover && position == ImageKey::CENTER {
        decoded.resize_to_fill(width, height, FilterType::Triangle)
    } else if cover {
        // Scale to cover, then crop at the position.
        let (iw, ih) = (decoded.width().max(1) as f32, decoded.height().max(1) as f32);
        let scale = (width as f32 / iw).max(height as f32 / ih);
        let (sw, sh) = (((iw * scale).ceil() as u32).max(width), ((ih * scale).ceil() as u32).max(height));
        let scaled = decoded.resize_exact(sw, sh, FilterType::Triangle);
        let x = ((sw - width) as f32 * position[0].min(1000) as f32 / 1000.0).round() as u32;
        let y = ((sh - height) as f32 * position[1].min(1000) as f32 / 1000.0).round() as u32;
        scaled.crop_imm(x, y, width, height)
    } else {
        decoded.resize(width, height, FilterType::Triangle)
    };
    drop(decoded);
    Ok(render_image(resized))
}

/// `image` as GPUI draws it (BGRA).
fn render_image(image: image::DynamicImage) -> RenderImage {
    let mut buffer = image.into_rgba8();
    for pixel in buffer.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    RenderImage::new(vec![image::Frame::new(buffer)])
}

type Answers = Arc<Mutex<HashMap<u32, mpsc::Sender<(u16, Vec<u8>)>>>>;

enum Source {
    Http,
    Data,
    /// A file on disk (`file:` URL).
    File,
    /// Waiting for the main process's answer to this request id (made by the caller).
    Protocol(mpsc::Receiver<(u16, Vec<u8>)>, u32),
    /// The worker asks the main process when it starts the job.
    LazyProtocol,
}

struct Job {
    key: ImageKey,
    source: Source,
}

/// Why a job produced no image.
enum Stop {
    /// No node wants the key any more: nothing was (or no more was) fetched.
    Cancelled,
    Failed(anyhow::Error),
}

/// What the workers and the loader share.
struct Shared {
    /// Newest last; workers take the newest (what the user is looking at now).
    jobs: Mutex<Vec<Job>>,
    ready: Condvar,
    closed: AtomicBool,
    /// The keys some node still wants (`None` until the view says): a job for any other key is
    /// dropped before it fetches and again before it decodes.
    wanted: Mutex<Option<HashSet<ImageKey>>>,
    answers: Answers,
    port: Option<ProtocolPort>,
}

impl Shared {
    fn is_wanted(&self, key: &ImageKey) -> bool {
        self.wanted.lock().unwrap().as_ref().is_none_or(|w| w.contains(key))
    }
}

/// Fetches and decodes images on two worker threads, newest request first. A request for a key no
/// node wants any more ([`ImageLoader::set_wanted`]) is cancelled instead of fetched.
pub struct ImageLoader {
    shared: Arc<Shared>,
    done: async_channel::Sender<ImageDone>,
    schemes: Vec<String>,
    requested: AtomicUsize,
    /// http(s) images fail at once, without a connection ([`OFFLINE_ENV`]).
    offline: bool,
}

/// Set to `1`, http(s) images fail at once with an `error` event and no socket is opened (tests
/// that must not touch the network); `data:`, `file:` and the app's own schemes still load.
pub const OFFLINE_ENV: &str = "KARUI_IMAGE_OFFLINE";

/// Whether [`OFFLINE_ENV`]'s value turns offline mode on: only `1` does.
pub fn offline_from_env(value: Option<&str>) -> bool {
    value == Some("1")
}

fn scheme_of(url: &str) -> &str {
    url.split_once(':').map_or("", |(scheme, _)| scheme)
}

impl Drop for ImageLoader {
    fn drop(&mut self) {
        self.shared.closed.store(true, Ordering::Relaxed);
        self.shared.ready.notify_all();
    }
}

impl ImageLoader {
    /// `schemes` are the app's own (registered) schemes; finished images go to `done`. A request
    /// for such a scheme needs a protocol id from the caller (see `request`).
    pub fn new(schemes: Vec<String>, done: async_channel::Sender<ImageDone>) -> ImageLoader {
        ImageLoader::with_port(schemes, done, None)
    }

    /// Like [`ImageLoader::new`]; with a `port`, requests for a registered scheme need no id: the
    /// worker asks the main process when it starts the job.
    pub fn with_port(schemes: Vec<String>, done: async_channel::Sender<ImageDone>, port: Option<ProtocolPort>) -> ImageLoader {
        let shared = Arc::new(Shared {
            jobs: Mutex::new(Vec::new()),
            ready: Condvar::new(),
            closed: AtomicBool::new(false),
            wanted: Mutex::new(None),
            answers: Arc::default(),
            port,
        });
        for n in 0..2 {
            let (shared, done) = (Arc::clone(&shared), done.clone());
            std::thread::Builder::new()
                .name(format!("karui-image-{n}"))
                .spawn(move || {
                    let agent = ureq::AgentBuilder::new()
                        .timeout_connect(Duration::from_secs(10))
                        .timeout(Duration::from_secs(30))
                        .user_agent("karui")
                        .build();
                    loop {
                        let job = {
                            let mut jobs = shared.jobs.lock().unwrap();
                            loop {
                                if shared.closed.load(Ordering::Relaxed) {
                                    return;
                                }
                                if let Some(job) = jobs.pop() {
                                    break job;
                                }
                                jobs = shared.ready.wait(jobs).unwrap();
                            }
                        };
                        let Job { key, source } = job;
                        let message = match run(&agent, &key, source, &shared) {
                            Ok(image) => ImageDone::Ready(key, Arc::new(image)),
                            Err(Stop::Cancelled) => ImageDone::Cancelled(key),
                            Err(Stop::Failed(err)) => ImageDone::Failed(key, format!("{err:#}")),
                        };
                        if done.send_blocking(message).is_err() {
                            return;
                        }
                    }
                })
                .expect("spawning an image worker");
        }
        let offline = offline_from_env(std::env::var(OFFLINE_ENV).ok().as_deref());
        ImageLoader { shared, done, schemes, requested: AtomicUsize::new(0), offline }
    }

    /// Turns offline mode on or off, whatever [`OFFLINE_ENV`] says.
    pub fn offline(mut self, on: bool) -> ImageLoader {
        self.offline = on;
        self
    }

    /// Whether `url` is one of the app's own schemes, which the main process answers.
    pub fn is_protocol_url(&self, url: &str) -> bool {
        let scheme = scheme_of(url);
        self.schemes.iter().any(|s| s.eq_ignore_ascii_case(scheme))
    }

    /// Tells the loader which keys some node still wants. Jobs for others are cancelled.
    pub fn set_wanted(&self, keys: HashSet<ImageKey>) {
        *self.shared.wanted.lock().unwrap() = Some(keys);
    }

    /// Fetches and decodes `key` (`key.cover`: fill the size, else fit in it). `protocol_id` is
    /// the id of the protocol request for a registered scheme (`HostCore::next_protocol_request`);
    /// without one, a loader with a port asks the main process itself, when the job starts.
    /// Exactly one `ImageDone` follows.
    pub fn request(&self, key: ImageKey, protocol_id: Option<u32>) {
        self.requested.fetch_add(1, Ordering::Relaxed);
        let source = if key.url.starts_with("data:") {
            Source::Data
        } else if self.is_protocol_url(&key.url) {
            match protocol_id {
                Some(id) => {
                    let (tx, rx) = mpsc::channel();
                    self.shared.answers.lock().unwrap().insert(id, tx);
                    Source::Protocol(rx, id)
                }
                None if self.shared.port.is_some() => Source::LazyProtocol,
                None => return self.fail(key, "a registered scheme needs a protocol request id"),
            }
        } else if key.url.starts_with("https://") || key.url.starts_with("http://") {
            if self.offline {
                return self.fail(key, &format!("offline: http(s) images are off ({OFFLINE_ENV}=1)"));
            }
            Source::Http
        } else if key.url.starts_with("file://") {
            Source::File
        } else if let Some(reason) = key.url.strip_prefix(crate::tags::REFUSED) {
            let reason = reason.to_owned();
            return self.fail(key, &reason);
        } else {
            let message = format!("unsupported image URL scheme {:?}", scheme_of(&key.url));
            return self.fail(key, &message);
        };
        self.shared.jobs.lock().unwrap().push(Job { key, source });
        self.shared.ready.notify_one();
    }

    fn fail(&self, key: ImageKey, message: &str) {
        let _ = self.done.try_send(ImageDone::Failed(key, message.to_owned()));
    }

    /// Whether `request_id` is a protocol request this loader is waiting on.
    pub fn owns_request(&self, request_id: u32) -> bool {
        self.shared.answers.lock().unwrap().contains_key(&request_id)
    }

    /// The main process's answer to a protocol request (`HostCore` calls this).
    pub fn answer_protocol(&self, request_id: u32, status: u16, body: Vec<u8>) {
        if let Some(tx) = self.shared.answers.lock().unwrap().remove(&request_id) {
            let _ = tx.send((status, body));
        }
    }

    /// How many requests were made so far.
    pub fn request_count(&self) -> usize {
        self.requested.load(Ordering::Relaxed)
    }
}

fn run(agent: &ureq::Agent, key: &ImageKey, source: Source, shared: &Shared) -> Result<RenderImage, Stop> {
    if !shared.is_wanted(key) {
        return Err(Stop::Cancelled);
    }
    let bytes = match source {
        Source::Http => fetch_http(agent, &key.url).map_err(Stop::Failed)?,
        Source::Data => data_url_bytes(&key.url).map_err(Stop::Failed)?,
        Source::File => file_bytes(&key.url).map_err(Stop::Failed)?,
        Source::Protocol(rx, id) => wait_for_answer(shared, rx, id)?,
        Source::LazyProtocol => {
            let port = shared.port.as_ref().expect("a lazy protocol job needs a port");
            let (tx, rx) = mpsc::channel();
            let id = port.reserve();
            shared.answers.lock().unwrap().insert(id, tx);
            port.send(id, &key.url);
            wait_for_answer(shared, rx, id)?
        }
    };
    if !shared.is_wanted(key) {
        return Err(Stop::Cancelled);
    }
    decode_for_key(&bytes, key).map_err(Stop::Failed)
}

fn wait_for_answer(shared: &Shared, rx: mpsc::Receiver<(u16, Vec<u8>)>, id: u32) -> Result<Vec<u8>, Stop> {
    let answer = rx.recv_timeout(PROTOCOL_TIMEOUT);
    shared.answers.lock().unwrap().remove(&id);
    let (status, body) = answer.map_err(|_| Stop::Failed(anyhow::anyhow!("no answer to the protocol request")))?;
    if !(200..300).contains(&status) {
        return Err(Stop::Failed(anyhow::anyhow!("the protocol handler answered {status}")));
    }
    Ok(body)
}

fn fetch_http(agent: &ureq::Agent, url: &str) -> anyhow::Result<Vec<u8>> {
    let response = agent
        .get(url)
        .call()
        .map_err(|e| anyhow::anyhow!("fetching {url}: {e}"))?;
    let mut body = Vec::new();
    response
        .into_reader()
        .take(LIMIT + 1)
        .read_to_end(&mut body)
        .context("reading the response")?;
    if body.len() as u64 > LIMIT {
        bail!("the response is larger than {} MB", LIMIT / 1024 / 1024);
    }
    Ok(body)
}

/// The bytes of a `file:` URL's file.
fn file_bytes(url: &str) -> anyhow::Result<Vec<u8>> {
    let path = crate::commands::file_url_path(url).context("not a file URL")?;
    let size = std::fs::metadata(&path).with_context(|| format!("reading {}", path.display()))?.len();
    if size > LIMIT {
        bail!("the file is larger than {} MB", LIMIT / 1024 / 1024);
    }
    std::fs::read(&path).with_context(|| format!("reading {}", path.display()))
}

/// The bytes of a `data:` URL (base64 or percent-encoded).
fn data_url_bytes(url: &str) -> anyhow::Result<Vec<u8>> {
    use base64::Engine as _;
    let rest = url.strip_prefix("data:").context("not a data URL")?;
    let (head, data) = rest.split_once(',').context("a data URL needs a comma")?;
    if head.split(';').any(|p| p.eq_ignore_ascii_case("base64")) {
        let compact: String = data.chars().filter(|c| !c.is_whitespace()).collect();
        let compact = compact.trim_end_matches('=');
        return base64::engine::general_purpose::STANDARD_NO_PAD
            .decode(compact)
            .context("decoding base64");
    }
    let bytes = data.as_bytes();
    let (mut out, mut i) = (Vec::with_capacity(bytes.len()), 0);
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(h), Some(l)) = (
                (bytes[i + 1] as char).to_digit(16),
                (bytes[i + 2] as char).to_digit(16),
            )
        {
            out.push((h * 16 + l) as u8);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    Ok(out)
}

/// Where a node is relative to the viewport (only `lazy` images care).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Zone {
    /// Within [`LAZY_MARGIN`]: load.
    Near,
    /// Within [`KEEP_MARGIN`]: keep what is loaded.
    Held,
    /// Beyond: release.
    Far,
}

fn zone_of(bounds: Option<Bounds<Pixels>>, viewport: Size<Pixels>, lazy: bool) -> Zone {
    if !lazy {
        return Zone::Near;
    }
    let Some(b) = bounds else { return Zone::Far };
    let view = Bounds::new(point(px(0.), px(0.)), viewport);
    if view.dilate(px(LAZY_MARGIN)).intersects(&b) {
        Zone::Near
    } else if view.dilate(px(KEEP_MARGIN)).intersects(&b) {
        Zone::Held
    } else {
        Zone::Far
    }
}

/// How far (px) `bounds` is from the viewport; 0 when it is inside. Nearer loads first.
fn distance(bounds: Option<Bounds<Pixels>>, viewport: Size<Pixels>) -> f32 {
    let Some(b) = bounds else { return f32::MAX / 4.0 };
    let (top, bottom) = (f32::from(b.origin.y), f32::from(b.bottom()));
    let (left, right) = (f32::from(b.origin.x), f32::from(b.right()));
    let dy = (top - f32::from(viewport.height)).max(-bottom).max(0.0);
    let dx = (left - f32::from(viewport.width)).max(-right).max(0.0);
    dx + dy
}

/// How a node's decode size follows its layout.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Sizing {
    /// A CSS-sized image: the laid-out size x scale, rounded up to 32.
    Layout,
    /// A CSS-sized `object-fit: cover` image (see [`cover_size`]).
    Cover,
    /// No CSS size: a fixed decode that does not follow the layout (which follows it).
    Fixed,
    /// A coloured SVG: the exact laid-out size x scale, at most [`SVG_MAX_PX`].
    Exact,
    /// A Markdown image: fits within this size (px), whatever its own layout.
    Capped(u32, u32),
}

/// The decode size for `bounds`, or `None` while a laid-out size is needed and not known yet.
fn target_of(bounds: Option<Bounds<Pixels>>, scale: f32, sizing: Sizing) -> Option<(u32, u32)> {
    match sizing {
        Sizing::Fixed => return Some((INTRINSIC_PX, INTRINSIC_PX)),
        Sizing::Capped(w, h) => return Some((w, h)),
        _ => {}
    }
    let size = bounds?.size;
    if f32::from(size.width) <= 0.0 || f32::from(size.height) <= 0.0 {
        return None;
    }
    Some(match sizing {
        Sizing::Exact => {
            let exact = |v: f32| ((v * scale - 0.01).ceil().max(1.0) as u32).min(SVG_MAX_PX);
            (exact(f32::from(size.width)), exact(f32::from(size.height)))
        }
        Sizing::Cover => cover_size(f32::from(size.width) * scale, f32::from(size.height) * scale),
        _ => target_size(size, scale),
    })
}

/// What the view's bounds recorder compares a frame's bounds with: when the zone or the decode
/// size of an image node changes, another frame is due.
#[derive(Clone, Copy)]
pub(crate) struct Watch {
    lazy: bool,
    sizing: Sizing,
    zone: Zone,
    target: Option<(u32, u32)>,
}

impl Watch {
    pub(crate) fn changed(&self, bounds: Bounds<Pixels>, viewport: Size<Pixels>, scale: f32) -> bool {
        zone_of(Some(bounds), viewport, self.lazy) != self.zone || target_of(Some(bounds), scale, self.sizing) != self.target
    }
}

pub(crate) type SharedWatch = Rc<RefCell<HashMap<u64, Watch>>>;

#[derive(Default)]
struct NodeImage {
    src: String,
    /// The decode wanted at the current size.
    key: Option<ImageKey>,
    /// The decode on screen (the previous size's until the new one is ready).
    shown: Option<ImageKey>,
    loaded_sent: bool,
    error_sent: bool,
}

struct SvgEntry {
    fingerprint: u64,
    monochrome: bool,
    markup: Vec<u8>,
    /// A coloured SVG's raster in the cache.
    key: Option<ImageKey>,
}

/// Where an image node is in its life, for tests and tools.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageStatus {
    /// Not requested (no `src`, lazy and out of range, or not laid out yet).
    Idle,
    Loading,
    Ready,
    Failed,
}

/// A URL that decoded once and failed on a later fetch is tried again after this long.
const RETRY_AFTER: Duration = Duration::from_secs(10);

/// A window's images: the cache, the loader and what each node is showing.
#[derive(Default)]
pub(crate) struct ImageState {
    pub(crate) loader: Option<Arc<ImageLoader>>,
    pub(crate) schemes: Vec<String>,
    /// The page's folder, which relative and `app:` image paths resolve against.
    pub(crate) app_dir: Option<std::path::PathBuf>,
    pub(crate) pump: Option<gpui::Task<()>>,
    /// Where the workers report to the pump (tests feed it from the test's own thread).
    pub(crate) pump_tx: Option<async_channel::Sender<ImageDone>>,
    /// Tests: the view drains finished images when it renders instead of being woken by the
    /// workers (GPUI's test scheduler refuses wake-ups from other threads).
    pub(crate) polled: bool,
    pub(crate) finished: Option<async_channel::Receiver<ImageDone>>,
    cache: HashMap<ImageKey, Arc<RenderImage>>,
    inflight: HashSet<ImageKey>,
    /// URLs that failed, with why and when.
    failed: HashMap<String, (String, Instant)>,
    /// URLs that decoded at least once: a later failure never takes their picture away.
    loaded_urls: HashSet<String>,
    nodes: HashMap<u64, NodeImage>,
    pub(crate) watch: SharedWatch,
    svgs: HashMap<u64, SvgEntry>,
}

impl ImageState {
    /// Takes in what a worker finished. Returns the image and SVG nodes that use its decode or
    /// its URL: they draw differently now (see `piece`).
    pub(crate) fn apply(&mut self, done: ImageDone) -> Vec<u64> {
        let (key, by_url) = match &done {
            ImageDone::Ready(key, _) => (key.clone(), true),
            ImageDone::Failed(key, _) => (key.clone(), true),
            ImageDone::Cancelled(key) => (key.clone(), false),
        };
        let mut affected: Vec<u64> = self
            .nodes
            .iter()
            .filter(|(_, n)| n.key.as_ref() == Some(&key) || n.shown.as_ref() == Some(&key) || (by_url && n.src == key.url))
            .map(|(id, _)| *id)
            .chain(self.svgs.iter().filter(|(_, e)| e.key.as_ref() == Some(&key)).map(|(id, _)| *id))
            .collect();
        affected.sort_unstable();
        match done {
            ImageDone::Ready(key, image) => {
                self.inflight.remove(&key);
                self.failed.remove(&key.url);
                self.loaded_urls.insert(key.url.clone());
                self.cache.insert(key, image);
            }
            ImageDone::Failed(key, why) => {
                self.inflight.remove(&key);
                if !self.loaded_urls.contains(&key.url) {
                    eprintln!("karui: image {}: {why}", key.url.chars().take(120).collect::<String>());
                }
                self.failed.insert(key.url, (why, Instant::now()));
            }
            ImageDone::Cancelled(key) => {
                self.inflight.remove(&key);
            }
        }
        affected
    }

    /// A request that could not be started (the frame retries it).
    pub(crate) fn unrequest(&mut self, key: &ImageKey) {
        self.inflight.remove(key);
    }

    /// Whether `url` is not to be fetched now: it failed, and it never decoded (never retried) or
    /// it did and failed again just now.
    fn blocked(&self, url: &str) -> bool {
        match self.failed.get(url) {
            None => false,
            Some((_, at)) => !self.loaded_urls.contains(url) || at.elapsed() < RETRY_AFTER,
        }
    }

    /// Applies what the workers finished (polled mode).
    /// Returns the nodes the finished images were for (see [`ImageState::apply`]).
    pub(crate) fn drain(&mut self) -> Vec<u64> {
        let mut affected = Vec::new();
        while let Some(done) = self.finished.as_ref().and_then(|rx| rx.try_recv().ok()) {
            affected.extend(self.apply(done));
        }
        affected
    }

    /// The decode image node `id` wants now (tests).
    pub(crate) fn wanted_key(&self, id: u64) -> Option<ImageKey> {
        self.nodes.get(&id)?.key.clone()
    }

    pub(crate) fn status(&self, id: u64) -> ImageStatus {
        let Some(node) = self.nodes.get(&id) else { return ImageStatus::Idle };
        if node.shown.as_ref().is_some_and(|k| self.cache.contains_key(k)) {
            ImageStatus::Ready
        } else if self.blocked(&node.src) {
            ImageStatus::Failed
        } else if node.key.is_some() {
            ImageStatus::Loading
        } else {
            ImageStatus::Idle
        }
    }

    /// The keys nodes want decoded.
    pub(crate) fn wanted_keys(&self) -> HashSet<ImageKey> {
        self.nodes.values().filter_map(|n| n.key.clone()).collect()
    }

    /// Forgets nodes that are gone and releases decoded images nothing shows or wants.
    /// `kept`: the reused pieces' nodes, which count as seen.
    pub(crate) fn prune(&mut self, seen_images: &HashSet<u64>, seen_svgs: &HashSet<u64>, kept: &HashSet<u64>, window: &mut Window) {
        self.nodes.retain(|id, _| seen_images.contains(id) || kept.contains(id));
        self.watch.borrow_mut().retain(|id, _| seen_images.contains(id) || seen_svgs.contains(id) || kept.contains(id));
        self.svgs.retain(|id, _| seen_svgs.contains(id) || kept.contains(id));
        if let Some(loader) = &self.loader {
            loader.set_wanted(self.wanted_keys());
        }
        let used: HashSet<&ImageKey> = self
            .nodes
            .values()
            .flat_map(|n| [n.key.as_ref(), n.shown.as_ref()])
            .chain(self.svgs.values().map(|e| e.key.as_ref()))
            .flatten()
            .collect();
        let stale: Vec<ImageKey> = self.cache.keys().filter(|k| !used.contains(k)).cloned().collect();
        for key in stale {
            if let Some(image) = self.cache.remove(&key) {
                let _ = window.drop_image(image);
            }
        }
    }

    /// How many decoded images are held, and their pixel bytes.
    pub(crate) fn cached(&self) -> (usize, usize) {
        let bytes = self.cache.values().map(|i| i.as_bytes(0).map_or(0, <[u8]>::len)).sum();
        (self.cache.len(), bytes)
    }
}

/// What a frame shows of one image (see `Builder::track_picture`).
enum Picture {
    /// It never loaded and its fetch failed.
    Failed { first: bool },
    /// Nothing to draw yet.
    Pending,
    Ready { image: Arc<RenderImage>, first: bool },
}

/// What `Builder` collects for the end of the frame.
#[derive(Default)]
pub(crate) struct FrameImages {
    pub(crate) seen_images: HashSet<u64>,
    pub(crate) seen_svgs: HashSet<u64>,
    /// Decodes to start, with how far (px) their node is from the viewport.
    pub(crate) wanted: Vec<(ImageKey, f32)>,
    /// `load` and `error` events (JSON) to send once the host core is free.
    pub(crate) events: Vec<String>,
}

impl Builder<'_, '_> {
    /// Image node `id`'s part in this frame: what it wants decoded (`make_key` at the decode size)
    /// given where it is (`at`: its zone, decode size and distance from the viewport), the fetch to
    /// start, and the picture to show. `first` marks the first time it failed or got a picture.
    fn track_picture(
        &mut self,
        id: u64,
        src: &str,
        lazy: bool,
        sizing: Sizing,
        (zone, target, dist): (Zone, Option<(u32, u32)>, f32),
        make_key: impl FnOnce(u32, u32) -> ImageKey,
    ) -> Picture {
        let state = &mut *self.images;
        let blocked = state.blocked(src);
        let node = state.nodes.entry(id).or_default();
        if node.src != src {
            *node = NodeImage { src: src.to_owned(), ..Default::default() };
        }
        state.watch.borrow_mut().insert(id, Watch { lazy, sizing, zone, target });
        match (zone, target) {
            (Zone::Far, _) => {
                node.key = None;
                node.shown = None;
            }
            (Zone::Near, Some((width_px, height_px))) => {
                let key = make_key(width_px, height_px);
                if node.key.as_ref() != Some(&key) {
                    node.key = Some(key);
                }
            }
            _ => {}
        }
        if blocked && !node.loaded_sent {
            let first = !node.error_sent;
            node.error_sent = true;
            return Picture::Failed { first };
        }
        if !blocked
            && let Some(key) = &node.key
            && !state.cache.contains_key(key)
            && state.inflight.insert(key.clone())
        {
            self.frame_images.wanted.push((key.clone(), dist));
        }
        if let Some(key) = node.key.clone().filter(|k| state.cache.contains_key(k)) {
            node.shown = Some(key);
        }
        let Some(image) = node.shown.as_ref().and_then(|k| state.cache.get(k)).cloned() else { return Picture::Pending };
        let first = !node.loaded_sent;
        node.loaded_sent = true;
        Picture::Ready { image, first }
    }

    /// A picture in a Markdown document (see `markdown`), as image `id` (a made-up id, never a
    /// node's): always lazy, decoded to fit within `cap` (px; never enlarged; `None` while the
    /// block's width is not known), and drawn to fit within `max` (CSS px, width and height). It
    /// sends the page no `load` or `error` event. `None` while there is nothing to draw (not
    /// loaded, out of range, or failed).
    pub(crate) fn markdown_image(&mut self, id: u64, src: &str, cap: Option<(u32, u32)>, max: (f32, f32)) -> Option<AnyElement> {
        self.frame_images.seen_images.insert(id);
        let viewport = self.window.viewport_size();
        let bounds = self.last_bounds.borrow().get(&id).copied();
        let zone = if cap.is_some() { zone_of(bounds, viewport, true) } else { Zone::Far };
        let sizing = cap.map_or(Sizing::Fixed, |(w, h)| Sizing::Capped(w, h));
        let make_key = |width_px, height_px| ImageKey {
            url: src.to_owned(),
            width_px,
            height_px,
            cover: false,
            position: ImageKey::CENTER,
            shrink_only: true,
        };
        let at = (zone, cap, distance(bounds, viewport));
        let Picture::Ready { image, .. } = self.track_picture(id, src, true, sizing, at, make_key) else { return None };
        // One decoded pixel is a CSS px (as a browser draws an image), fitted within `max`: a
        // shrunk decode (on a scaled display, more pixels than px) is drawn at the cap.
        let pixels = image.size(0);
        let (w, h) = (pixels.width.0.max(1) as f32, pixels.height.0.max(1) as f32);
        let fit = (max.0.max(1.0) / w).min(max.1.max(1.0) / h).min(1.0);
        Some(gpui::img(ImageSource::Render(image)).object_fit(ObjectFit::Contain).w(px(w * fit)).h(px(h * fit)).into_any_element())
    }

    /// Whether image `id` failed for good (never loaded).
    pub(crate) fn image_failed(&self, id: u64) -> bool {
        self.images.status(id) == ImageStatus::Failed
    }

    /// The picture inside an `<img>` node's box, or `None` while there is nothing to draw (not
    /// loaded yet, out of range, or failed: the box alone, with the node's own style).
    pub(crate) fn image_child(&mut self, id: u64, props: &Props, decl: &Decl) -> Option<AnyElement> {
        let src = props.src.as_deref().filter(|s| !s.is_empty())?;
        let resolved = crate::tags::resolve_image_src(src, self.images.app_dir.as_deref(), &self.images.schemes);
        let src = resolved.as_str();
        self.frame_images.seen_images.insert(id);
        let viewport = self.window.viewport_size();
        let scale = self.window.scale_factor();
        let bounds = self.last_bounds.borrow().get(&id).copied();
        let intrinsic = decl.width.is_none() && decl.height.is_none() && decl.aspect_ratio.is_none();
        let cover = decl.object_fit_cover == Some(true);
        let sizing = match (intrinsic, cover) {
            (true, _) => Sizing::Fixed,
            (false, true) => Sizing::Cover,
            (false, false) => Sizing::Layout,
        };
        let zone = zone_of(bounds, viewport, props.lazy);
        let target = target_of(bounds, scale, sizing);
        let dist = distance(bounds, viewport);
        // The parent's rounded corners stand in for an overflow clip (GPUI clips to rectangles).
        let own = base_refinement(decl, &self.ctx).corner_radii;
        let radii = match own.top_left {
            Some(_) => own,
            None => self.tree.parent(id).map_or(own.clone(), |p| self.parent_radii(p)),
        };

        let position = if cover { ImageKey::position_of(decl.object_position) } else { ImageKey::CENTER };
        let make_key = |width_px, height_px| ImageKey {
            url: src.to_owned(),
            width_px,
            height_px,
            cover,
            position,
            shrink_only: false,
        };
        let image = match self.track_picture(id, src, props.lazy, sizing, (zone, target, dist), make_key) {
            Picture::Failed { first } => {
                // Never loaded and failed: tell the page once, then show the box alone.
                if first {
                    self.frame_images.events.push(events::node_json("error", id));
                }
                return None;
            }
            Picture::Pending => return None,
            Picture::Ready { image, first } => {
                if first {
                    self.frame_images.events.push(events::node_json("load", id));
                }
                image
            }
        };
        let mut picture = gpui::img(ImageSource::Render(image.clone()))
            .object_fit(if cover { ObjectFit::Cover } else { ObjectFit::Contain })
            .grayscale(decl.grayscale.is_some_and(|g| g > 0.5));
        picture.style().corner_radii = radii;
        Some(if intrinsic {
            // As big as its pixels say, in layout points, whatever the decode size: the layout
            // never feeds back into the decode.
            let pixels = image.size(0);
            picture.w(px(pixels.width.0 as f32 / scale)).h(px(pixels.height.0 as f32 / scale)).into_any_element()
        } else {
            picture.size_full().into_any_element()
        })
    }

    /// The drawing inside an `<svg>` node's box: its markup, as a tinted mask when monochrome and
    /// as a raster at the laid-out size otherwise (kept in the same cache as covers, so it is
    /// released the same way). The markup is rebuilt only when the subtree's props changed.
    /// `rotate` (degrees, from an animation) turns it about its centre; only a monochrome SVG
    /// (GPUI's svg element) can be turned, a raster one is drawn unturned.
    pub(crate) fn svg_child(&mut self, id: u64, decl: &Decl, rotate: Option<f32>) -> AnyElement {
        self.frame_images.seen_svgs.insert(id);
        let fingerprint = svg_fingerprint(self.tree, id);
        let stale = self.images.svgs.get(&id).is_none_or(|e| e.fingerprint != fingerprint);
        if stale {
            let (markup, monochrome) = svg_markup(self.tree, id);
            self.images.svgs.insert(id, SvgEntry { fingerprint, monochrome, markup: markup.into_bytes(), key: None });
        }
        if self.images.svgs[&id].monochrome {
            let markup = self.images.svgs[&id].markup.clone();
            let tint = self.text_color(id, decl);
            let mut svg = gpui::svg().data(&markup).text_color(tint).size_full();
            if let Some(degrees) = rotate {
                if crate::interact::RECORD_DIAGNOSTICS {
                    self.shared.rotations.borrow_mut().insert(id, degrees);
                }
                svg = svg.with_transformation(gpui::Transformation::rotate(gpui::radians(degrees.to_radians())));
            }
            return svg.into_any_element();
        }

        let scale = self.window.scale_factor();
        let bounds = self.last_bounds.borrow().get(&id).copied();
        let target = target_of(bounds, scale, Sizing::Exact);
        self.images.watch.borrow_mut().insert(
            id,
            Watch { lazy: false, sizing: Sizing::Exact, zone: Zone::Near, target },
        );
        let Some((width_px, height_px)) = target else { return gpui::div().into_any_element() };
        let key = ImageKey {
            url: format!("svg:{fingerprint:x}"),
            width_px,
            height_px,
            cover: false,
            position: ImageKey::CENTER,
            shrink_only: false,
        };
        if !self.images.cache.contains_key(&key) {
            let sized = svg_markup_sized(self.tree, id, (width_px, height_px));
            // GPUI renders an SVG at twice the scale it is given (and marks the raster 2x).
            match self.cx.svg_renderer().render_single_frame(sized.as_bytes(), 0.5) {
                Ok(raster) => {
                    self.images.cache.insert(key.clone(), raster);
                }
                Err(err) => {
                    eprintln!("karui: inline svg: {err}");
                    return gpui::div().into_any_element();
                }
            }
        }
        let image = self.images.cache[&key].clone();
        self.images.svgs.get_mut(&id).expect("just inserted").key = Some(key);
        gpui::img(ImageSource::Render(image)).size_full().into_any_element()
    }

    fn parent_radii(&mut self, parent: u64) -> gpui::CornersRefinement<gpui::AbsoluteLength> {
        let Some(NodeKind::Element { props, .. }) = self.tree.node(parent).map(|n| &n.kind) else { return Default::default() };
        let mut decl = props.class_name.as_deref().map(|c| self.styles.resolve(c).base.clone()).unwrap_or_default();
        if let Some(inline) = &props.style {
            decl.merge_from(inline);
        }
        base_refinement(&decl, &self.ctx).corner_radii
    }

    /// The `color` a node inherits: its own, its nearest ancestor's, or the page's.
    fn text_color(&mut self, id: u64, own: &Decl) -> Hsla {
        if let Some(c) = &own.color {
            return paint(c, &self.ctx);
        }
        let tree = self.tree;
        let mut at = tree.parent(id);
        while let Some(parent) = at {
            if let Some(NodeKind::Element { props, .. }) = tree.node(parent).map(|n| &n.kind) {
                let mut decl = props.class_name.as_deref().map(|c| self.styles.resolve(c).base.clone()).unwrap_or_default();
                if let Some(inline) = &props.style {
                    decl.merge_from(inline);
                }
                if let Some(c) = &decl.color {
                    return paint(c, &self.ctx);
                }
            }
            at = tree.parent(parent);
        }
        self.styles.root().color.as_ref().map(|c| paint(c, &self.ctx)).unwrap_or_else(gpui::black)
    }
}

#[cfg(test)]
mod limit_tests {
    use super::*;

    /// A PNG that is a signature and an IHDR declaring `w` x `h` (8-bit RGBA), with no pixel data.
    fn png_declaring(w: u32, h: u32) -> Vec<u8> {
        let mut chunk = b"IHDR".to_vec();
        chunk.extend_from_slice(&w.to_be_bytes());
        chunk.extend_from_slice(&h.to_be_bytes());
        chunk.extend_from_slice(&[8, 6, 0, 0, 0]);
        let mut crc = 0xffff_ffffu32;
        for b in &chunk {
            crc ^= *b as u32;
            for _ in 0..8 {
                crc = if crc & 1 != 0 { 0xedb8_8320 ^ (crc >> 1) } else { crc >> 1 };
            }
        }
        let mut png = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
        png.extend_from_slice(&13u32.to_be_bytes());
        png.extend_from_slice(&chunk);
        png.extend_from_slice(&(!crc).to_be_bytes());
        png
    }

    #[test]
    fn an_image_declaring_huge_dimensions_fails_fast_as_an_image_error() {
        let png = png_declaring(60_000, 60_000);
        let started = std::time::Instant::now();
        let err = decode_to_render_image(&png, (100, 100), false).err().expect("refused");
        assert!(started.elapsed() < std::time::Duration::from_secs(2));
        assert!(format!("{err:#}").to_lowercase().contains("limit"), "{err:#}");
    }

    #[test]
    fn an_ordinary_image_still_decodes() {
        let mut buf = std::io::Cursor::new(Vec::new());
        image::DynamicImage::new_rgba8(64, 48).write_to(&mut buf, image::ImageFormat::Png).unwrap();
        assert!(decode_to_render_image(buf.get_ref(), (32, 32), false).is_ok());
    }
}
