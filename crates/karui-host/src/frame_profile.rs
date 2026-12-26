//! The per-frame profile: what each frame the view built cost, by part, and how much it built.
//!
//! A frame's entry is an accumulator. `WindowView::render` opens it (GPUI renders the window's
//! root view on every draw) with what it measured (the whole-tree passes, style resolution and the
//! rest of the build) and counted; each cached piece that renders later in the same draw (see
//! `piece`) adds its own build to it. GPUI's phases for that frame (`Window::last_frame_timing`)
//! are only known after its draw and present, so they close the entry at the start of the next
//! frame (or when a reader closes the frame, see `WindowView::close_frame_profile`).

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use gpui::FrameTiming;
use serde::Serialize;

/// How many frames the view keeps.
pub const PROFILE_RING: usize = 600;

/// What the bench drive was doing when a frame was built.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum DrivePhase {
    Scroll,
    Typing,
}

/// One frame. Durations are in ms.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FrameProfile {
    /// The whole-tree passes before the build (element ids, disclosure, scroll wants, node
    /// states), run only when their inputs changed (see `view::FrameInputs`).
    pub walk: f64,
    /// Style resolution (`styled_decl`).
    pub style: f64,
    /// The rest of the render: building the elements.
    pub build: f64,
    /// GPUI's request-layout minus the render, plus its prepaint (taffy layout and prepaint).
    pub layout: f64,
    pub paint: f64,
    /// The platform draw call (zero where the platform does not present, as in tests).
    pub present: f64,
    /// Placing and reusing the pieces (included in build and layout): the start of the frame's
    /// piece bookkeeping, handing each piece root to its piece, keeping the reused pieces' nodes,
    /// and the layout fix-up that puts their bounds back.
    pub pieces: f64,
    /// Pieces whose render ran (each cached-view miss or measure counts once).
    pub pieces_rendered: u32,
    /// Nodes (elements and text) turned into GPUI elements.
    pub nodes_built: u32,
    /// `styled_decl` computations.
    pub styles_computed: u32,
    /// Parents whose style was resolved for their children's `divide-y` border.
    pub divider_parent_lookups: u32,
    pub whole_tree_passes: u32,
    /// Element nodes in the page.
    pub elements: u32,
    /// The bench drive's phase when the frame was built (none outside a drive).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub phase: Option<DrivePhase>,
}

pub(crate) fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1e3
}

/// What one render counts while it builds.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct BuildCounters {
    pub(crate) style: Duration,
    pub(crate) styles_computed: u32,
    pub(crate) divider_parent_lookups: u32,
    pub(crate) nodes_built: u32,
    /// See [`FrameProfile::pieces`].
    pub(crate) pieces: Duration,
}

/// The view's frames: a ring of the last [`PROFILE_RING`], the newest possibly still waiting for
/// GPUI's numbers.
#[derive(Debug, Default)]
pub(crate) struct Profiles {
    ring: VecDeque<FrameProfile>,
    /// The newest entry's render time (the root's), while GPUI's numbers for it are still to come.
    open_render: Option<Duration>,
    /// The pieces' render time in the newest entry, still open.
    open_pieces: Duration,
    /// The window draw the newest entry is for (`Window::karui_draws`).
    open_draw: u64,
    /// Stamped on each frame built from now on.
    pub(crate) phase: Option<DrivePhase>,
}

impl Profiles {
    /// Attaches GPUI's numbers for the newest frame, if it waits for them. `timing` is the last
    /// frame GPUI drew, which is that frame as long as no other was drawn since.
    /// `fixup` is how long the frame's piece layout fix-up took.
    pub(crate) fn close(&mut self, timing: FrameTiming, fixup: Duration) {
        let Some(render) = self.open_render.take() else { return };
        let pieces = std::mem::take(&mut self.open_pieces);
        let Some(p) = self.ring.back_mut() else { return };
        p.pieces += ms(fixup);
        // The render runs inside the root's request-layout, or its prepaint when the root is a
        // cached view (Task 13); the pieces render inside the request-layout (measured) or the
        // prepaint (cached).
        p.layout = ms((timing.request_layout + timing.prepaint).saturating_sub(render).saturating_sub(pieces));
        p.paint = ms(timing.paint);
        p.present = ms(timing.present);
    }

    /// Records a frame the render just built.
    pub(crate) fn push(&mut self, render: Duration, walk: Duration, passes: u32, elements: usize, build: BuildCounters, draw: u64) {
        if self.ring.len() == PROFILE_RING {
            self.ring.pop_front();
        }
        self.ring.push_back(FrameProfile {
            walk: ms(walk),
            style: ms(build.style),
            build: ms(render.saturating_sub(walk).saturating_sub(build.style)),
            nodes_built: build.nodes_built,
            styles_computed: build.styles_computed,
            divider_parent_lookups: build.divider_parent_lookups,
            pieces: ms(build.pieces),
            whole_tree_passes: passes,
            elements: elements.try_into().unwrap_or(u32::MAX),
            phase: self.phase,
            ..FrameProfile::default()
        });
        self.open_render = Some(render);
        self.open_pieces = Duration::ZERO;
        self.open_draw = draw;
    }

    /// Adds a cached piece's render, `render` long, to the frame being drawn (window draw
    /// `draw`). A piece renders during the draw whose root render opened the newest entry. In a
    /// draw that renders no root (a paint-only frame, Task 13), the first piece closes the last
    /// entry (`timing` and `fixup` are that frame's) and opens one of its own, with no whole-tree
    /// pass.
    pub(crate) fn add_piece(&mut self, render: Duration, build: BuildCounters, draw: u64, timing: FrameTiming, fixup: &std::cell::Cell<Duration>) {
        if self.open_render.is_none() || self.open_draw != draw {
            if self.open_render.is_some() {
                self.close(timing, fixup.take());
            }
            self.push(Duration::ZERO, Duration::ZERO, 0, 0, BuildCounters::default(), draw);
        }
        let Some(p) = self.ring.back_mut() else { return };
        p.style += ms(build.style);
        p.build += ms(render.saturating_sub(build.style));
        p.nodes_built += build.nodes_built;
        p.styles_computed += build.styles_computed;
        p.divider_parent_lookups += build.divider_parent_lookups;
        p.pieces += ms(build.pieces);
        p.pieces_rendered += 1;
        p.phase = p.phase.or(self.phase);
        self.open_pieces += render;
    }

    pub(crate) fn last(&self) -> Option<FrameProfile> {
        self.ring.back().copied()
    }

    /// Every frame kept, oldest first; the ring is left empty.
    pub(crate) fn take(&mut self) -> Vec<FrameProfile> {
        self.open_render = None;
        self.open_pieces = Duration::ZERO;
        self.ring.drain(..).collect()
    }
}

/// Times the whole-tree passes of one render.
#[derive(Default)]
pub(crate) struct Walk {
    pub(crate) time: Duration,
    pub(crate) passes: u32,
}

impl Walk {
    pub(crate) fn pass<R>(&mut self, f: impl FnOnce() -> R) -> R {
        let start = Instant::now();
        let out = f();
        self.time += start.elapsed();
        self.passes += 1;
        out
    }
}
