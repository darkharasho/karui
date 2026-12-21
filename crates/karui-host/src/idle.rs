//! When a page has gone quiet. Pure bookkeeping: the UI loop feeds it the pages that drew and
//! asks which are due, so it is testable without a clock or a window.

use std::collections::HashMap;
use std::time::{Duration, Instant};

/// How long a page draws nothing before it counts as quiet.
pub const QUIET: Duration = Duration::from_millis(1000);

/// Each page that drew is due once, [`QUIET`] after its last batch.
#[derive(Debug, Default)]
pub struct QuietTimer {
    /// Pages that drew since they last fired, with the time of their last batch.
    last_batch: HashMap<u32, Instant>,
}

impl QuietTimer {
    /// Page `wc` applied a batch at `now`; this re-arms it.
    pub fn batch(&mut self, wc: u32, now: Instant) {
        self.last_batch.insert(wc, now);
    }

    /// The pages quiet since `now - QUIET`, each reported once until it draws again.
    pub fn due(&mut self, now: Instant) -> Vec<u32> {
        let mut due: Vec<u32> = self
            .last_batch
            .iter()
            .filter(|(_, last)| now.saturating_duration_since(**last) >= QUIET)
            .map(|(wc, _)| *wc)
            .collect();
        due.sort_unstable();
        for wc in &due {
            self.last_batch.remove(wc);
        }
        due
    }

    /// When the next page falls due, if any is waiting.
    pub fn next_deadline(&self) -> Option<Instant> {
        self.last_batch.values().min().map(|last| *last + QUIET)
    }
}
