//! `karui --bench-drive <spec.json>`: after the first screen, scrolls the page's game grid and
//! types into its search box, as the Electron probe (`bench/probe.js`) does on the same
//! `data-bench` nodes, and times the frames.
//!
//! - Scroll: `scroll_steps` wheel events of `scroll_px` at the centre of the `scroll_target` node,
//!   one per frame, turning back at either end. Each sample is the interval between the frame
//!   before the step and the frame after it, read in GPUI's next-frame callbacks (they run at the
//!   start of each frame, as `requestAnimationFrame` callbacks do in Chromium).
//! - Typing: `type_text` into the `type_target` input, one key every `key_interval_ms`. Each sample
//!   runs from the keystroke to the start of the frame after the first frame that draws the page's
//!   new `value` (the page has answered, through React on the renderer thread, and that frame was
//!   presented). Frames keep running for the whole typing phase ([`KeepFrames`]), as the Electron
//!   probe keeps Chromium's with a `requestAnimationFrame` loop. The field is focused before the
//!   loop starts and the first key comes two frames later, as in the probe.
//! - Typing trace: each key is followed through the round trip ([`TypingTrace`]): the host
//!   stamps the `input` event's send (`interact`), the answer batch's receipt and apply
//!   (`commands`), the renderer thread stamps when the page's dispatcher got the event and when it
//!   committed the answer (`karui_renderer::trace`), and the drive reads the frames.

use std::cell::{Cell, RefCell};
use std::path::Path;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    AnyWindowHandle, App, AsyncApp, BackgroundExecutor, Entity, Keystroke, Modifiers, PlatformInput, ScrollDelta, ScrollEvent, TouchPhase,
    point, px,
};
use karui_tree::{NodeKind, Tree};
use serde::{Deserialize, Serialize};

use crate::commands::NodeFocus;
use crate::frame_profile::{DrivePhase, FrameProfile};
use crate::view::WindowView;

/// What the drive does. The bench writes every field; the defaults are the same values.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DriveSpec {
    /// How long after the first screen the drive starts (the bench reads memory before that).
    pub start_after_ms: u64,
    /// `data-bench` of the scroll container.
    pub scroll_target: String,
    pub scroll_steps: u32,
    /// One wheel step, in CSS px.
    pub scroll_px: f32,
    /// `data-bench` of the text input.
    pub type_target: String,
    pub type_text: String,
    pub key_interval_ms: u64,
    /// A keystroke not drawn within this fails the typing samples.
    pub frame_timeout_ms: u64,
}

impl Default for DriveSpec {
    fn default() -> DriveSpec {
        DriveSpec {
            start_after_ms: 5000,
            scroll_target: "grid-scroll".into(),
            scroll_steps: 60,
            scroll_px: 120.0,
            type_target: "game-search".into(),
            type_text: "valheim".into(),
            key_interval_ms: 120,
            frame_timeout_ms: 2000,
        }
    }
}

impl DriveSpec {
    pub fn load(path: &Path) -> anyhow::Result<DriveSpec> {
        let text = std::fs::read_to_string(path).map_err(|e| anyhow::anyhow!("reading {}: {e}", path.display()))?;
        serde_json::from_str(&text).map_err(|e| anyhow::anyhow!("{}: {e}", path.display()))
    }
}

/// What the drive measured.
#[derive(Clone, Debug, Default)]
pub struct DriveResult {
    /// One frame interval per scroll step, ms.
    pub frame_ms: Vec<f64>,
    /// Keystroke to the frame after the new text was drawn, ms.
    pub type_ms: Vec<f64>,
    /// When the drive started, ms since the Unix epoch.
    pub started_unix_ms: u128,
    /// Whether the window was active from the start of the drive to its end, frame by frame (an
    /// inactive one is held to 30 fps).
    pub window_active: Option<bool>,
    /// What went wrong (the samples taken before it are kept).
    pub fail: Option<String>,
    /// The frames built while scrolling and typing, oldest first, each tagged with its phase.
    pub profile: Vec<FrameProfile>,
    /// Frames that started during the typing phase, between keys too ([`KeepFrames`]); not
    /// posted.
    pub typing_frames: u32,
    /// One per timed keystroke, in order: where its time went.
    pub typing_trace: Vec<TypingTrace>,
}

/// One keystroke followed through the round trip. Every time but `key_at` is in ms after the
/// keystroke; `key_at` is when the key was pressed, in ms after the first key.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TypingTrace {
    pub key_at: f64,
    /// The host sent the field's `input` event to the renderer (`None`, "missing", if the probe
    /// never saw it go out).
    pub event_sent: Option<f64>,
    /// The page's dispatcher on the renderer thread took the `input` event (`None` without a
    /// renderer). The field keeps its name: the queue wait before it is everything the renderer
    /// thread ran first.
    pub event_dequeued: Option<f64>,
    /// The renderer committed the batch that answers it (`None` without a renderer).
    pub batch_sent: Option<f64>,
    /// The UI thread took that batch in (after the page check). `None` ("missing") if the probe
    /// never saw the answering batch, as for both stamps below; the drive still drew the answer.
    pub batch_received: Option<f64>,
    /// The batch is in the tree (the view is told in the same turn).
    pub batch_applied: Option<f64>,
    /// The start of the first frame that draws it.
    pub drawn: f64,
    /// The start of the frame after it: the sample's end.
    pub presented: f64,
}

/// What the UI thread stamps for the key being traced.
struct Probe {
    wc: u32,
    node: u64,
    /// The `value` that answers the key.
    expected: String,
    clock: BackgroundExecutor,
    event_sent: Option<Instant>,
    /// (received, applied, the batch's generation) of the batch that put `expected` in the tree.
    answer: Option<(Instant, Instant, u64)>,
}

thread_local! {
    static PROBE: RefCell<Option<Probe>> = const { RefCell::new(None) };
}

/// The text field `node` of web contents `wc` sent its `input` event (the first one counts).
pub(crate) fn trace_event_sent(wc: u32, node: u64) {
    PROBE.with_borrow_mut(|probe| {
        if let Some(p) = probe.as_mut().filter(|p| p.wc == wc && p.node == node && p.event_sent.is_none()) {
            p.event_sent = Some(p.clock.now());
        }
    });
}

/// A batch of `wc`'s shown page came in: when, if a key of that page is being traced.
pub(crate) fn trace_batch_received(wc: u32) -> Option<Instant> {
    PROBE.with_borrow(|probe| probe.as_ref().filter(|p| p.wc == wc && p.answer.is_none()).map(|p| p.clock.now()))
}

/// The batch received at `received` (`generation`) is in `tree`: it is the answer if the field
/// now holds the expected value.
pub(crate) fn trace_batch_applied(wc: u32, received: Instant, tree: &Tree, generation: u64) {
    PROBE.with_borrow_mut(|probe| {
        let Some(p) = probe.as_mut().filter(|p| p.wc == wc && p.answer.is_none()) else { return };
        let value = match tree.node(p.node).map(|n| &n.kind) {
            Some(NodeKind::Element { props, .. }) => props.value.as_deref(),
            _ => None,
        };
        if value == Some(p.expected.as_str()) {
            p.answer = Some((received, p.clock.now(), generation));
        }
    });
}

impl WindowView {
    /// Scroll container `id`'s offset from its top and its largest offset (CSS px), as of the last
    /// frame.
    pub fn bench_scroll_metrics(&self, id: u64) -> Option<(f32, f32)> {
        let handle = self.scroll.borrow().get(&id).cloned()?;
        Some((-f32::from(handle.offset().y), f32::from(handle.max_offset().y)))
    }

    /// Whether text field `id` shows `text` as the page's own `value` (or, for an uncontrolled
    /// field, in the field).
    fn bench_shows(&self, id: u64, text: &str, cx: &App) -> bool {
        let prop = self.core.try_borrow().ok().and_then(|core| match &core.tree(self.wc)?.node(id)?.kind {
            NodeKind::Element { props, .. } => Some(props.value.clone()),
            NodeKind::Text(_) => None,
        });
        match prop {
            Some(Some(value)) => value == text,
            _ => self.input_text(id, cx).as_deref() == Some(text),
        }
    }

    fn bench_node(&self, name: &str) -> Option<u64> {
        self.core.try_borrow().ok()?.tree(self.wc)?.find_bench(name)
    }
}

/// Starts the drive on `window`; `done` gets the result (also when the window closed midway).
pub fn start(
    window: AnyWindowHandle,
    view: Entity<WindowView>,
    spec: DriveSpec,
    cx: &mut App,
    done: impl FnOnce(DriveResult) + 'static,
) {
    cx.spawn(async move |cx| {
        let mut result = DriveResult::default();
        cx.background_executor().timer(Duration::from_millis(spec.start_after_ms)).await;
        result.started_unix_ms = crate::bench::unix_ms();
        // A user scrolling or typing has the window focused (and GPUI holds an inactive window to
        // 30 fps): activate it the way the platform does, wait until GPUI says it is active, and
        // report whether it stayed so through the drive.
        let mut fails = Vec::new();
        let stayed = Cell::new(true);
        match activate(window, cx).await {
            Ok(true) => {}
            Ok(false) => {
                stayed.set(false);
                fails.push(format!("the window did not become active within {ACTIVATION_TIMEOUT:?}"));
            }
            Err(e) => {
                stayed.set(false);
                fails.push(e);
            }
        }
        // The frames before the drive (first screen, activation) are not its own.
        let _ = profile_phase(window, &view, cx, Some(DrivePhase::Scroll));
        if let Err(e) = scroll(window, &view, &spec, cx, &stayed, &mut result.frame_ms).await {
            fails.push(format!("scroll: {e}"));
        }
        let mut frames = profile_phase(window, &view, cx, Some(DrivePhase::Typing)).unwrap_or_default();
        // As the Electron probe does: focus the field, start the frame loop, and press the first
        // key two frames later, so the focus is drawn before the first key's clock starts and the
        // first key lands on running frames, not on the first frame of the loop.
        let focused = focus_field(window, &view, &spec, cx);
        let kept = KeepFrames::start(window, cx);
        let settled = match (&focused, &kept) {
            (Ok(_), Ok(_)) => next_frame(window, cx, &stayed).await.and(next_frame(window, cx, &stayed).await),
            (Err(e), _) | (_, Err(e)) => Err(e.clone()),
        };
        match settled.and(focused) {
            Ok(id) => {
                let (samples, traces) = (&mut result.type_ms, &mut result.typing_trace);
                if let Err(e) = typing(window, &view, &spec, id, cx, &stayed, samples, traces).await {
                    fails.push(format!("typing: {e}"));
                }
            }
            Err(e) => fails.push(format!("typing: {e}")),
        }
        result.typing_frames = kept.map_or(0, |k| k.stop());
        frames.extend(profile_phase(window, &view, cx, None).unwrap_or_default());
        result.profile = frames.into_iter().filter(|p| p.phase.is_some()).collect();
        result.window_active = Some(stayed.get());
        result.fail = (!fails.is_empty()).then(|| fails.join("; "));
        done(result);
    })
    .detach();
}

fn ms(d: Duration) -> f64 {
    (d.as_secs_f64() * 1e5).round() / 100.0
}

const CLOSED: &str = "the window closed";

/// Reads the view (and the window) once.
fn with_view<R>(
    window: AnyWindowHandle,
    view: &Entity<WindowView>,
    cx: &mut AsyncApp,
    f: impl FnOnce(&WindowView, &App) -> R,
) -> Result<R, String> {
    window.update(cx, |_, _, app| f(view.read(app), app)).map_err(|_| CLOSED.to_string())
}

/// Stamps the frames built from now on with `phase`. Returns the frames built since the last
/// call, the last one closed (GPUI's phases attached).
fn profile_phase(
    window: AnyWindowHandle,
    view: &Entity<WindowView>,
    cx: &mut AsyncApp,
    phase: Option<DrivePhase>,
) -> Result<Vec<FrameProfile>, String> {
    window
        .update(cx, |_, window, app| {
            view.update(app, |v, _| {
                v.close_frame_profile(window);
                v.set_profile_phase(phase);
                v.take_frame_profiles()
            })
        })
        .map_err(|_| CLOSED.to_string())
}

/// Keeps the window's frames running until stopped (or dropped): a next-frame callback that asks
/// for the next one. An idle GPUI window parks its frame loop, and on Wayland the next frame
/// request then runs a frame at once, off the compositor's clock (`FrameRequestSource::
/// LocalSchedule`); with frames running there is no such frame, so a keystroke's drawing frame is
/// a frame of the running loop, as the Electron probe's `requestAnimationFrame` loop makes
/// Chromium's. Frames with nothing to draw are not drawn; they only tick.
pub struct KeepFrames {
    on: Rc<Cell<bool>>,
    ticks: Rc<Cell<u32>>,
}

impl KeepFrames {
    pub fn start(window: AnyWindowHandle, cx: &mut AsyncApp) -> Result<KeepFrames, String> {
        let on = Rc::new(Cell::new(true));
        let ticks = Rc::new(Cell::new(0));
        let (o, t) = (on.clone(), ticks.clone());
        window.update(cx, move |_, window, _| keep_ticking(window, o, t)).map_err(|_| CLOSED.to_string())?;
        Ok(KeepFrames { on, ticks })
    }

    /// Stops the loop (its last callback does not ask again) and returns how many frames it saw.
    pub fn stop(self) -> u32 {
        self.on.set(false);
        self.ticks.get()
    }
}

impl Drop for KeepFrames {
    fn drop(&mut self) {
        self.on.set(false);
    }
}

fn keep_ticking(window: &mut gpui::Window, on: Rc<Cell<bool>>, ticks: Rc<Cell<u32>>) {
    window.on_next_frame(move |window, _| {
        if on.get() {
            ticks.set(ticks.get() + 1);
            keep_ticking(window, on, ticks);
        }
    });
}

/// Waits for the start of the window's next frame and returns when it was and whether the window
/// was active then.
async fn next_frame_active(window: AnyWindowHandle, cx: &mut AsyncApp) -> Result<(Instant, bool), String> {
    let (tx, rx) = async_channel::bounded(1);
    window
        .update(cx, |_, window, _| {
            window.on_next_frame(move |window, cx| {
                let _ = tx.try_send((cx.background_executor().now(), window.is_window_active()));
            })
        })
        .map_err(|_| CLOSED.to_string())?;
    rx.recv().await.map_err(|_| CLOSED.to_string())
}

/// The start of the next frame; clears `stayed` if the window was not active then.
async fn next_frame(window: AnyWindowHandle, cx: &mut AsyncApp, stayed: &Cell<bool>) -> Result<Instant, String> {
    let (at, active) = next_frame_active(window, cx).await?;
    if !active {
        stayed.set(false);
    }
    Ok(at)
}

/// How long the drive waits for its window to become active.
pub const ACTIVATION_TIMEOUT: Duration = Duration::from_secs(3);
/// How often (in frames) the activation request is repeated while waiting.
const ACTIVATION_RETRY_FRAMES: u32 = 30;

/// Activates the window through GPUI (`Window::activate_window`: the platform's own activation,
/// which reports back through the same callback a user's focus does) and waits until GPUI counts
/// it as active. False after [`ACTIVATION_TIMEOUT`].
async fn activate(window: AnyWindowHandle, cx: &mut AsyncApp) -> Result<bool, String> {
    let start = cx.background_executor().now();
    let mut frame = 0u32;
    loop {
        if frame % ACTIVATION_RETRY_FRAMES == 0 {
            window.update(cx, |_, window, _| window.activate_window()).map_err(|_| CLOSED.to_string())?;
        }
        let (at, active) = next_frame_active(window, cx).await?;
        if active {
            return Ok(true);
        }
        if at.saturating_duration_since(start) > ACTIVATION_TIMEOUT {
            return Ok(false);
        }
        frame += 1;
    }
}

async fn scroll(
    window: AnyWindowHandle,
    view: &Entity<WindowView>,
    spec: &DriveSpec,
    cx: &mut AsyncApp,
    stayed: &Cell<bool>,
    frames: &mut Vec<f64>,
) -> Result<(), String> {
    let name = &spec.scroll_target;
    let id = with_view(window, view, cx, |v, _| v.bench_node(name))?.ok_or_else(|| format!("no [data-bench={name}]"))?;
    let at = with_view(window, view, cx, |v, _| v.bounds_of(id))?
        .ok_or_else(|| format!("[data-bench={name}] was not laid out"))?
        .center();
    let metrics = |v: &WindowView, _: &App| v.bench_scroll_metrics(id);
    match with_view(window, view, cx, metrics)? {
        Some((_, max)) if max > 0.0 => {}
        _ => return Err(format!("[data-bench={name}] does not scroll")),
    }
    let mut down = true;
    let mut last = next_frame(window, cx, stayed).await?;
    for _ in 0..spec.scroll_steps {
        let (top, max) = with_view(window, view, cx, metrics)?.ok_or_else(|| format!("[data-bench={name}] is gone"))?;
        if down && top >= max - 0.5 {
            down = false;
        } else if !down && top <= 0.5 {
            down = true;
        }
        // A negative y delta scrolls the content down (towards larger `scrollTop`).
        let dy = if down { -spec.scroll_px } else { spec.scroll_px };
        let event = PlatformInput::Scroll(ScrollEvent {
            position: at,
            delta: ScrollDelta::Pixels(point(px(0.), px(dy))),
            modifiers: Modifiers::none(),
            touch_phase: TouchPhase::Moved,
            source: Default::default(),
        });
        window.update(cx, |_, window, app| window.dispatch_event(event, app)).map_err(|_| CLOSED.to_string())?;
        let now = next_frame(window, cx, stayed).await?;
        frames.push(ms(now.saturating_duration_since(last)));
        last = now;
    }
    Ok(())
}

/// Focuses the `type_target` field; returns its node.
fn focus_field(window: AnyWindowHandle, view: &Entity<WindowView>, spec: &DriveSpec, cx: &mut AsyncApp) -> Result<u64, String> {
    let name = &spec.type_target;
    let id = with_view(window, view, cx, |v, _| v.bench_node(name))?.ok_or_else(|| format!("no [data-bench={name}]"))?;
    window
        .update(cx, |_, window, app| view.update(app, |v, cx| v.node_focus(NodeFocus::Focus(id), window, cx)))
        .map_err(|_| CLOSED.to_string())?;
    Ok(id)
}

/// Types `spec.type_text` into field `id` (focused by [`focus_field`]).
#[allow(clippy::too_many_arguments)]
async fn typing(
    window: AnyWindowHandle,
    view: &Entity<WindowView>,
    spec: &DriveSpec,
    id: u64,
    cx: &mut AsyncApp,
    stayed: &Cell<bool>,
    samples: &mut Vec<f64>,
    traces: &mut Vec<TypingTrace>,
) -> Result<(), String> {
    let wc = with_view(window, view, cx, |v, _| v.wc)?;
    // What is in the field already (normally nothing) stays in front of what is typed.
    let mut expected = with_view(window, view, cx, |v, app| v.input_text(id, app))?.unwrap_or_default();
    let timeout = Duration::from_millis(spec.frame_timeout_ms);
    let start = cx.background_executor().now();
    let result = async {
        for (k, ch) in spec.type_text.chars().enumerate() {
            let due = start + Duration::from_millis(spec.key_interval_ms * k as u64);
            let now = cx.background_executor().now();
            if due > now {
                cx.background_executor().timer(due - now).await;
            }
            expected.push(ch);
            let key = if ch == ' ' { "space".to_string() } else { ch.to_string() };
            let keystroke = Keystroke { modifiers: Modifiers::none(), key, key_char: Some(ch.to_string()) };
            let clock = cx.background_executor().clone();
            PROBE.set(Some(Probe { wc, node: id, expected: expected.clone(), clock, event_sent: None, answer: None }));
            karui_renderer::trace::arm(true);
            let pressed = cx.background_executor().now();
            window
                .update(cx, |_, window, app| window.dispatch_keystroke(keystroke, app))
                .map_err(|_| CLOSED.to_string())?;
            loop {
                let frame = next_frame(window, cx, stayed).await?;
                // A frame draws right after its start: an answer applied after this frame started
                // (its batch came in on a later turn of the UI thread, before this read) is drawn
                // by the next frame, not this one.
                let applied = PROBE.with_borrow(|p| p.as_ref().and_then(|p| p.answer).map(|(_, applied, _)| applied));
                if drawn_by(frame, applied) && with_view(window, view, cx, |v, app| v.bench_shows(id, &expected, app))? {
                    let presented = next_frame(window, cx, stayed).await?;
                    samples.push(ms(presented.saturating_duration_since(pressed)));
                    let probe = PROBE.take();
                    traces.push(trace_of(probe, karui_renderer::trace::take(), pressed, start, frame, presented));
                    break;
                }
                if frame.saturating_duration_since(pressed) > timeout {
                    return Err(format!("keystroke {k} ({ch:?}) not drawn within {timeout:?}"));
                }
            }
        }
        Ok::<(), String>(())
    }
    .await;
    PROBE.set(None);
    karui_renderer::trace::arm(false);
    result
}

/// Whether the frame that started at `frame` drew an answer applied at `applied` (`None`: not
/// seen by the probe, as for an uncontrolled field; the field's text decides then).
fn drawn_by(frame: Instant, applied: Option<Instant>) -> bool {
    applied.is_none_or(|applied| applied <= frame)
}

/// The trace of the key pressed at `pressed` from what was stamped for it.
fn trace_of(
    probe: Option<Probe>,
    stamps: Vec<karui_renderer::trace::Stamp>,
    pressed: Instant,
    first_key: Instant,
    drawn: Instant,
    presented: Instant,
) -> TypingTrace {
    use karui_renderer::trace::Stage;
    let after = |at: Instant| ms(at.saturating_duration_since(pressed));
    let (wc, event_sent, answer) = match &probe {
        Some(p) => (Some(p.wc), p.event_sent, p.answer),
        None => (None, None, None),
    };
    let ours = |s: &&karui_renderer::trace::Stamp| Some(s.web_contents_id) == wc;
    let event_dequeued =
        stamps.iter().filter(ours).find(|s| s.stage == Stage::EventDispatched { input: true }).map(|s| after(s.at));
    let batch_sent = answer.and_then(|(_, _, generation)| {
        stamps.iter().filter(ours).find(|s| s.stage == Stage::Committed { generation }).map(|s| after(s.at))
    });
    TypingTrace {
        key_at: ms(pressed.saturating_duration_since(first_key)),
        // A stamp the probe never made is recorded as missing, never made up.
        event_sent: event_sent.map(after),
        event_dequeued,
        batch_sent,
        batch_received: answer.map(|(received, _, _)| after(received)),
        batch_applied: answer.map(|(_, applied, _)| after(applied)),
        drawn: after(drawn),
        presented: after(presented),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_applied_after_a_frame_started_is_not_drawn_by_it() {
        let frame = Instant::now();
        let ms = Duration::from_millis;
        assert!(drawn_by(frame, Some(frame - ms(3))), "applied before the frame started");
        assert!(drawn_by(frame, Some(frame)));
        assert!(!drawn_by(frame, Some(frame + ms(1))), "applied after the frame started");
        assert!(drawn_by(frame, None), "no probe answer: the field's text decides");
    }

    /// Stamps the probe never made are recorded as missing, not filled in from the frames.
    #[test]
    fn a_trace_without_the_probes_stamps_marks_them_missing() {
        let pressed = Instant::now();
        let ms = Duration::from_millis;
        let t = trace_of(None, Vec::new(), pressed, pressed, pressed + ms(20), pressed + ms(36));
        assert_eq!((t.event_sent, t.batch_received, t.batch_applied), (None, None, None), "{t:?}");
        assert_eq!((t.event_dequeued, t.batch_sent), (None, None), "{t:?}");
        assert_eq!((t.drawn, t.presented), (20.0, 36.0), "{t:?}");
    }
}
