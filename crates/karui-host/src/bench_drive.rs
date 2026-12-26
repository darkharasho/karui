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
//!   probe keeps Chromium's with a `requestAnimationFrame` loop.

use std::cell::Cell;
use std::path::Path;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    AnyWindowHandle, App, AsyncApp, Entity, Keystroke, Modifiers, PlatformInput, ScrollDelta, ScrollEvent, TouchPhase,
    point, px,
};
use karui_tree::NodeKind;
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
        let kept = KeepFrames::start(window, cx);
        // The first key also lands on running frames, not on the first frame of the loop.
        let settled = match kept {
            Ok(_) => next_frame(window, cx, &stayed).await.and(next_frame(window, cx, &stayed).await),
            Err(ref e) => Err(e.clone()),
        };
        match settled {
            Ok(_) => {
                if let Err(e) = typing(window, &view, &spec, cx, &stayed, &mut result.type_ms).await {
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

async fn typing(
    window: AnyWindowHandle,
    view: &Entity<WindowView>,
    spec: &DriveSpec,
    cx: &mut AsyncApp,
    stayed: &Cell<bool>,
    samples: &mut Vec<f64>,
) -> Result<(), String> {
    let name = &spec.type_target;
    let id = with_view(window, view, cx, |v, _| v.bench_node(name))?.ok_or_else(|| format!("no [data-bench={name}]"))?;
    window
        .update(cx, |_, window, app| view.update(app, |v, cx| v.node_focus(NodeFocus::Focus(id), window, cx)))
        .map_err(|_| CLOSED.to_string())?;
    // What is in the field already (normally nothing) stays in front of what is typed.
    let mut expected = with_view(window, view, cx, |v, app| v.input_text(id, app))?.unwrap_or_default();
    let timeout = Duration::from_millis(spec.frame_timeout_ms);
    let start = cx.background_executor().now();
    for (k, ch) in spec.type_text.chars().enumerate() {
        let due = start + Duration::from_millis(spec.key_interval_ms * k as u64);
        let now = cx.background_executor().now();
        if due > now {
            cx.background_executor().timer(due - now).await;
        }
        expected.push(ch);
        let key = if ch == ' ' { "space".to_string() } else { ch.to_string() };
        let keystroke = Keystroke { modifiers: Modifiers::none(), key, key_char: Some(ch.to_string()) };
        let pressed = cx.background_executor().now();
        window
            .update(cx, |_, window, app| window.dispatch_keystroke(keystroke, app))
            .map_err(|_| CLOSED.to_string())?;
        loop {
            let frame = next_frame(window, cx, stayed).await?;
            if with_view(window, view, cx, |v, app| v.bench_shows(id, &expected, app))? {
                let presented = next_frame(window, cx, stayed).await?;
                samples.push(ms(presented.saturating_duration_since(pressed)));
                break;
            }
            if frame.saturating_duration_since(pressed) > timeout {
                return Err(format!("keystroke {k} ({ch:?}) not drawn within {timeout:?}"));
            }
        }
    }
    Ok(())
}
