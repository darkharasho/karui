//! The host-side image pipeline: fetch, decode, downscale to the laid-out size, and hand GPUI a
//! ready `RenderImage`. Memory is the spike's gate, so nothing is decoded at full size for longer
//! than the decode takes, and nothing is kept for a node that is gone or far out of view.
//!
//! - [`ImageLoader`] fetches on two worker threads (https with `ureq`, `data:` inline, the app's
//!   own schemes through the main process) and decodes there. The UI thread only gets finished
//!   [`ImageDone`]s.
//! - [`ImageState`] is a window's side: which node shows which decoded image, the cache, and the
//!   once-per-(node, src) `load`/`error` events. What bounds total decoded-image memory:
//!   a decoded image is at most (laid-out size x scale factor, rounded up to 32) pixels; only
//!   images of nodes within [`KEEP_MARGIN`] of the viewport are kept (lazy ones; others always);
//!   an image no node uses any more is dropped from the cache and from GPUI's atlas at once.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::io::Read as _;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Context as _, bail};
use gpui::prelude::*;
use gpui::{
    AnyElement, Bounds, Hsla, Image, ImageFormat, ImageSource, ObjectFit, Pixels, RenderImage,
    Size, Window, point, px,
};
use image::imageops::FilterType;
use karui_tree::{Decl, NodeKind, Props};

use crate::events;
use crate::style_map::{base_refinement, color};
use crate::svg::{svg_fingerprint, svg_markup};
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

/// What to decode: a URL at a size (the laid-out size x scale factor, rounded up to a multiple of
/// 32 so small layout changes do not re-decode).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ImageKey {
    pub url: String,
    pub width_px: u32,
    pub height_px: u32,
}

#[derive(Debug)]
pub enum ImageDone {
    Ready(ImageKey, Arc<RenderImage>),
    Failed(ImageKey, String),
}

/// `v` pixels, rounded up to a multiple of 32 (at least 32).
fn round_up_32(v: f32) -> u32 {
    // The epsilon keeps float noise (160.00001 x 2) from tipping a key into the next step.
    (((v - 0.01).ceil().max(1.0) as u32) + 31) / 32 * 32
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
    let decoded = image::load_from_memory(bytes).context("decoding the image")?;
    let (width, height) = (target.0.max(1), target.1.max(1));
    let resized = if cover {
        decoded.resize_to_fill(width, height, FilterType::Triangle)
    } else {
        decoded.resize(width, height, FilterType::Triangle)
    };
    drop(decoded);
    let mut buffer = resized.into_rgba8();
    for pixel in buffer.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    Ok(RenderImage::new(vec![image::Frame::new(buffer)]))
}

type Answers = Arc<Mutex<HashMap<u32, mpsc::Sender<(u16, Vec<u8>)>>>>;

enum Source {
    Http,
    Data,
    /// Waiting for the main process's answer to this request id.
    Protocol(mpsc::Receiver<(u16, Vec<u8>)>, u32),
}

struct Job {
    key: ImageKey,
    cover: bool,
    source: Source,
}

/// Fetches and decodes images on two worker threads.
pub struct ImageLoader {
    jobs: async_channel::Sender<Job>,
    done: async_channel::Sender<ImageDone>,
    schemes: Vec<String>,
    answers: Answers,
    requested: AtomicUsize,
}

fn scheme_of(url: &str) -> &str {
    url.split_once(':').map_or("", |(scheme, _)| scheme)
}

impl ImageLoader {
    /// `schemes` are the app's own (registered) schemes; finished images go to `done`.
    pub fn new(schemes: Vec<String>, done: async_channel::Sender<ImageDone>) -> ImageLoader {
        let (jobs, queue) = async_channel::unbounded::<Job>();
        let answers: Answers = Arc::default();
        for n in 0..2 {
            let (queue, done, answers) = (queue.clone(), done.clone(), Arc::clone(&answers));
            std::thread::Builder::new()
                .name(format!("karui-image-{n}"))
                .spawn(move || {
                    let agent = ureq::AgentBuilder::new()
                        .timeout_connect(Duration::from_secs(10))
                        .timeout(Duration::from_secs(30))
                        .user_agent("karui")
                        .build();
                    while let Ok(job) = queue.recv_blocking() {
                        let Job { key, cover, source } = job;
                        let result = run(&agent, &key, cover, source, &answers);
                        let message = match result {
                            Ok(image) => ImageDone::Ready(key, Arc::new(image)),
                            Err(err) => ImageDone::Failed(key, format!("{err:#}")),
                        };
                        if done.send_blocking(message).is_err() {
                            break;
                        }
                    }
                })
                .expect("spawning an image worker");
        }
        ImageLoader {
            jobs,
            done,
            schemes,
            answers,
            requested: AtomicUsize::new(0),
        }
    }

    /// Whether `url` is one of the app's own schemes, which the main process answers (the caller
    /// gets a protocol id from `HostCore::next_protocol_request` first).
    pub fn is_protocol_url(&self, url: &str) -> bool {
        let scheme = scheme_of(url);
        self.schemes.iter().any(|s| s.eq_ignore_ascii_case(scheme))
    }

    /// Fetches and decodes `key` to fill its size (`cover`). `protocol_id` is the id of the
    /// protocol request for a registered scheme. Exactly one `ImageDone` follows.
    pub fn request(&self, key: ImageKey, protocol_id: Option<u32>) {
        self.request_fit(key, protocol_id, true);
    }

    /// [`ImageLoader::request`] with the fit: `cover` fills the size, otherwise the image fits in it.
    pub fn request_fit(&self, key: ImageKey, protocol_id: Option<u32>, cover: bool) {
        self.requested.fetch_add(1, Ordering::Relaxed);
        let source = if key.url.starts_with("data:") {
            Source::Data
        } else if self.is_protocol_url(&key.url) {
            let Some(id) = protocol_id else {
                return self.fail(key, "a registered scheme needs a protocol request id");
            };
            let (tx, rx) = mpsc::channel();
            self.answers.lock().unwrap().insert(id, tx);
            Source::Protocol(rx, id)
        } else if key.url.starts_with("https://") || key.url.starts_with("http://") {
            Source::Http
        } else {
            let message = format!("unsupported image URL scheme {:?}", scheme_of(&key.url));
            return self.fail(key, &message);
        };
        let _ = self.jobs.try_send(Job { key, cover, source });
    }

    fn fail(&self, key: ImageKey, message: &str) {
        let _ = self
            .done
            .try_send(ImageDone::Failed(key, message.to_owned()));
    }

    /// Whether `request_id` is a protocol request this loader is waiting on.
    pub fn owns_request(&self, request_id: u32) -> bool {
        self.answers.lock().unwrap().contains_key(&request_id)
    }

    /// The main process's answer to a protocol request (`HostCore` calls this).
    pub fn answer_protocol(&self, request_id: u32, status: u16, body: Vec<u8>) {
        if let Some(tx) = self.answers.lock().unwrap().remove(&request_id) {
            let _ = tx.send((status, body));
        }
    }

    /// How many requests were made so far.
    pub fn request_count(&self) -> usize {
        self.requested.load(Ordering::Relaxed)
    }
}

fn run(
    agent: &ureq::Agent,
    key: &ImageKey,
    cover: bool,
    source: Source,
    answers: &Answers,
) -> anyhow::Result<RenderImage> {
    let bytes = match source {
        Source::Http => fetch_http(agent, &key.url)?,
        Source::Data => data_url_bytes(&key.url)?,
        Source::Protocol(rx, id) => {
            let answer = rx.recv_timeout(PROTOCOL_TIMEOUT);
            answers.lock().unwrap().remove(&id);
            let (status, body) =
                answer.map_err(|_| anyhow::anyhow!("no answer to the protocol request"))?;
            if !(200..300).contains(&status) {
                bail!("the protocol handler answered {status}");
            }
            body
        }
    };
    decode_to_render_image(&bytes, (key.width_px, key.height_px), cover)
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

/// The decode size for `bounds` (an image without a CSS size gets a fixed one; with a CSS size
/// that has not been laid out yet there is none).
fn target_of(bounds: Option<Bounds<Pixels>>, scale: f32, intrinsic: bool) -> Option<(u32, u32)> {
    let size = bounds?.size;
    if f32::from(size.width) <= 0.0 || f32::from(size.height) <= 0.0 {
        return intrinsic.then_some((INTRINSIC_PX, INTRINSIC_PX));
    }
    Some(target_size(size, scale))
}

/// What the view's bounds recorder compares a frame's bounds with: when the zone or the decode
/// size of an image node changes, another frame is due.
#[derive(Clone, Copy)]
pub(crate) struct Watch {
    lazy: bool,
    intrinsic: bool,
    zone: Zone,
    target: Option<(u32, u32)>,
}

impl Watch {
    pub(crate) fn changed(
        &self,
        bounds: Bounds<Pixels>,
        viewport: Size<Pixels>,
        scale: f32,
    ) -> bool {
        zone_of(Some(bounds), viewport, self.lazy) != self.zone
            || target_of(Some(bounds), scale, self.intrinsic) != self.target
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
    markup: Vec<u8>,
    /// For a coloured SVG: GPUI rasterises it as an image.
    image: Option<Arc<Image>>,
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

/// A window's images: the cache, the loader and what each node is showing.
#[derive(Default)]
pub(crate) struct ImageState {
    pub(crate) loader: Option<Arc<ImageLoader>>,
    pub(crate) attached: bool,
    pub(crate) schemes: Vec<String>,
    pub(crate) pump: Option<gpui::Task<()>>,
    /// Tests: the view drains finished images when it renders instead of being woken by the
    /// workers (GPUI's test scheduler refuses wake-ups from other threads).
    pub(crate) polled: bool,
    pub(crate) finished: Option<async_channel::Receiver<ImageDone>>,
    cache: HashMap<ImageKey, Arc<RenderImage>>,
    inflight: HashSet<ImageKey>,
    /// URLs that failed, with why. A URL is never fetched again.
    failed: HashMap<String, String>,
    nodes: HashMap<u64, NodeImage>,
    pub(crate) watch: SharedWatch,
    svgs: HashMap<u64, SvgEntry>,
}

impl ImageState {
    pub(crate) fn apply(&mut self, done: ImageDone) {
        match done {
            ImageDone::Ready(key, image) => {
                self.inflight.remove(&key);
                self.cache.insert(key, image);
            }
            ImageDone::Failed(key, why) => {
                self.inflight.remove(&key);
                eprintln!(
                    "karui: image {}: {why}",
                    key.url.chars().take(120).collect::<String>()
                );
                self.failed.insert(key.url, why);
            }
        }
    }

    /// Applies what the workers finished (polled mode).
    pub(crate) fn drain(&mut self) {
        while let Some(done) = self.finished.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.apply(done);
        }
    }

    pub(crate) fn status(&self, id: u64) -> ImageStatus {
        let Some(node) = self.nodes.get(&id) else {
            return ImageStatus::Idle;
        };
        if self.failed.contains_key(&node.src) {
            ImageStatus::Failed
        } else if node
            .shown
            .as_ref()
            .is_some_and(|k| self.cache.contains_key(k))
        {
            ImageStatus::Ready
        } else if node.key.is_some() {
            ImageStatus::Loading
        } else {
            ImageStatus::Idle
        }
    }

    /// Forgets nodes that are gone and releases decoded images nothing shows or wants.
    pub(crate) fn prune(
        &mut self,
        seen_images: &HashSet<u64>,
        seen_svgs: &HashSet<u64>,
        window: &mut Window,
    ) {
        self.nodes.retain(|id, _| seen_images.contains(id));
        self.watch
            .borrow_mut()
            .retain(|id, _| seen_images.contains(id));
        self.svgs.retain(|id, _| seen_svgs.contains(id));
        let used: HashSet<&ImageKey> = self
            .nodes
            .values()
            .flat_map(|n| [n.key.as_ref(), n.shown.as_ref()])
            .flatten()
            .collect();
        let stale: Vec<ImageKey> = self
            .cache
            .keys()
            .filter(|k| !used.contains(k))
            .cloned()
            .collect();
        for key in stale {
            if let Some(image) = self.cache.remove(&key) {
                let _ = window.drop_image(image);
            }
        }
    }

    /// How many decoded images are held, and their pixel bytes.
    pub(crate) fn cached(&self) -> (usize, usize) {
        let bytes = self
            .cache
            .values()
            .map(|i| i.as_bytes(0).map_or(0, <[u8]>::len))
            .sum();
        (self.cache.len(), bytes)
    }
}

/// What `Builder` collects for the end of the frame.
#[derive(Default)]
pub(crate) struct FrameImages {
    pub(crate) seen_images: HashSet<u64>,
    pub(crate) seen_svgs: HashSet<u64>,
    /// Decodes to start, with their fit (cover).
    pub(crate) wanted: Vec<(ImageKey, bool)>,
    /// `load` and `error` events (JSON) to send once the host core is free.
    pub(crate) events: Vec<String>,
}

impl Builder<'_, '_> {
    /// The picture inside an `<img>` node's box, or `None` while there is nothing to draw (not
    /// loaded yet, out of range, or failed: the box alone, with the node's own style).
    pub(crate) fn image_child(
        &mut self,
        id: u64,
        props: &Props,
        decl: &Decl,
    ) -> Option<AnyElement> {
        let src = props.src.as_deref().filter(|s| !s.is_empty())?;
        self.frame_images.seen_images.insert(id);
        let viewport = self.window.viewport_size();
        let scale = self.window.scale_factor();
        let bounds = self.last_bounds.borrow().get(&id).copied();
        let intrinsic =
            decl.width.is_none() && decl.height.is_none() && decl.aspect_ratio.is_none();
        let cover = decl.object_fit_cover == Some(true);
        let zone = zone_of(bounds, viewport, props.lazy);
        let target = target_of(bounds, scale, intrinsic);
        // The parent's rounded corners stand in for an overflow clip (GPUI clips to rectangles).
        let own = base_refinement(decl, &self.ctx).corner_radii;
        let radii = match own.top_left {
            Some(_) => own,
            None => self.tree.parent(id).map_or(own.clone(), |p| self.parent_radii(p)),
        };

        let state = &mut *self.images;
        let node = state.nodes.entry(id).or_default();
        if node.src != src {
            *node = NodeImage {
                src: src.to_owned(),
                ..Default::default()
            };
        }
        state.watch.borrow_mut().insert(
            id,
            Watch {
                lazy: props.lazy,
                intrinsic,
                zone,
                target,
            },
        );
        match (zone, target) {
            (Zone::Far, _) => {
                node.key = None;
                node.shown = None;
            }
            (Zone::Near, Some((width_px, height_px))) => {
                let key = ImageKey {
                    url: src.to_owned(),
                    width_px,
                    height_px,
                };
                if node.key.as_ref() != Some(&key) {
                    node.key = Some(key);
                }
            }
            _ => {}
        }
        if state.failed.contains_key(src) {
            if !node.error_sent {
                node.error_sent = true;
                self.frame_images
                    .events
                    .push(events::node_json("error", id));
            }
            return None;
        }
        if let Some(key) = &node.key
            && !state.cache.contains_key(key)
            && state.inflight.insert(key.clone())
        {
            self.frame_images.wanted.push((key.clone(), cover));
        }
        if let Some(key) = node.key.clone().filter(|k| state.cache.contains_key(k)) {
            node.shown = Some(key);
        }
        let image = state.cache.get(node.shown.as_ref()?)?.clone();
        if !node.loaded_sent {
            node.loaded_sent = true;
            self.frame_images.events.push(events::node_json("load", id));
        }
        let mut picture = gpui::img(ImageSource::Render(image))
            .object_fit(if cover {
                ObjectFit::Cover
            } else {
                ObjectFit::Contain
            })
            .grayscale(decl.grayscale.is_some_and(|g| g > 0.5));
        picture.style().corner_radii = radii;
        Some(if intrinsic {
            picture.into_any_element()
        } else {
            picture.size_full().into_any_element()
        })
    }

    /// The drawing inside an `<svg>` node's box: its markup, as a tinted mask when monochrome and
    /// as an image otherwise. The markup is rebuilt only when the subtree's props changed.
    pub(crate) fn svg_child(&mut self, id: u64, decl: &Decl) -> AnyElement {
        self.frame_images.seen_svgs.insert(id);
        let fingerprint = svg_fingerprint(self.tree, id);
        let stale = self
            .images
            .svgs
            .get(&id)
            .is_none_or(|e| e.fingerprint != fingerprint);
        if stale {
            let (markup, monochrome) = svg_markup(self.tree, id);
            let markup = markup.into_bytes();
            let image = (!monochrome)
                .then(|| Arc::new(Image::from_bytes(ImageFormat::Svg, markup.clone())));
            self.images.svgs.insert(
                id,
                SvgEntry {
                    fingerprint,
                    markup,
                    image,
                },
            );
        }
        let entry = &self.images.svgs[&id];
        if let Some(image) = entry.image.clone() {
            return gpui::img(ImageSource::Image(image))
                .size_full()
                .into_any_element();
        }
        let markup = entry.markup.clone();
        let tint = self.text_color(id, decl);
        gpui::svg()
            .data(&markup)
            .text_color(tint)
            .size_full()
            .into_any_element()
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
        if let Some(c) = own.color {
            return color(c);
        }
        let tree = self.tree;
        let mut at = tree.parent(id);
        while let Some(parent) = at {
            if let Some(NodeKind::Element { props, .. }) = tree.node(parent).map(|n| &n.kind) {
                let mut decl = props
                    .class_name
                    .as_deref()
                    .map(|c| self.styles.resolve(c).base.clone())
                    .unwrap_or_default();
                if let Some(inline) = &props.style {
                    decl.merge_from(inline);
                }
                if let Some(c) = decl.color {
                    return color(c);
                }
            }
            at = tree.parent(parent);
        }
        self.styles
            .root()
            .color
            .map(color)
            .unwrap_or_else(gpui::black)
    }
}
