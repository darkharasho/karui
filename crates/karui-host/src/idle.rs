//! When a page has gone quiet. Pure bookkeeping: the UI loop feeds it the pages that drew and
//! asks which are due, so it is testable without a clock or a window.

use std::collections::HashMap;
use std::time::{Duration, Instant};

/// How long a page draws nothing before it counts as quiet.
pub const QUIET: Duration = Duration::from_millis(1000);

/// The longest quiet period a page backs off to.
pub const MAX_QUIET: Duration = Duration::from_millis(8000);

/// A page that draws again within this many quiet periods of its last hint is updating on a
/// rhythm of its own, so its next quiet period is twice as long (up to [`MAX_QUIET`]). Later than
/// that it starts over at [`QUIET`].
const BACKOFF_WINDOW: u32 = 3;

/// Each page that drew is due once, a quiet period after its last batch. The period doubles for a
/// page that keeps going quiet and drawing again soon after, so one that updates about once a
/// second does not get a shrinking GC after every update.
#[derive(Debug, Default)]
pub struct QuietTimer {
    pages: HashMap<u32, Page>,
}

#[derive(Debug)]
struct Page {
    /// When the page last drew; `None` once it has been reported and not drawn since.
    pending: Option<Instant>,
    /// The quiet period that applies to the page now.
    period: Duration,
    /// When it was last reported, to tell whether it draws again soon.
    fired: Option<Instant>,
}

impl QuietTimer {
    /// Page `wc` applied a batch at `now`; this re-arms it.
    pub fn batch(&mut self, wc: u32, now: Instant) {
        let page = self.pages.entry(wc).or_insert(Page { pending: None, period: QUIET, fired: None });
        if page.pending.is_none() {
            // Drawing again after a report: soon after means back off, later means start over.
            page.period = match page.fired {
                Some(fired) if now.saturating_duration_since(fired) < page.period * BACKOFF_WINDOW => {
                    (page.period * 2).min(MAX_QUIET)
                }
                _ => QUIET,
            };
        }
        page.pending = Some(now);
    }

    /// The pages quiet for their period at `now`, each reported once until it draws again.
    pub fn due(&mut self, now: Instant) -> Vec<u32> {
        let mut due = Vec::new();
        for (wc, page) in &mut self.pages {
            if page.pending.is_some_and(|last| now.saturating_duration_since(last) >= page.period) {
                page.pending = None;
                page.fired = Some(now);
                due.push(*wc);
            }
        }
        due.sort_unstable();
        due
    }

    /// When the next page falls due, if any is waiting.
    pub fn next_deadline(&self) -> Option<Instant> {
        self.pages.values().filter_map(|p| p.pending.map(|last| last + p.period)).min()
    }

    /// Forgets a page that is gone.
    pub fn forget(&mut self, wc: u32) {
        self.pages.remove(&wc);
    }
}
