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

/// The most malloc arenas glibc creates. Its default is eight per core, and every thread that
/// allocates (the renderer's, the main runtime's, GPU driver threads) otherwise gets an arena of
/// its own, each holding freed memory it never gives back. Measured warm against 178.7 MB
/// uncapped: 2 gave 170.4 MB (+4 ms launch), 4 gave 174.6 MB (-0.5 ms).
pub const ARENA_MAX: i32 = 2;

/// How long after the GC hints go out the heap is trimmed, so the trim follows the shrinking GCs.
pub const TRIM_DELAY: Duration = Duration::from_millis(500);

/// Caps glibc's malloc arenas at `n`. Call it first thing in `main`, before any thread starts:
/// threads that already have an arena keep it. Calling `mallopt` rather than exporting
/// `MALLOC_ARENA_MAX` keeps the setting out of the environment of the processes HML launches.
/// Does nothing where the allocator is not glibc's.
pub fn cap_malloc_arenas(n: i32) {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    // SAFETY: `mallopt` only sets an allocator parameter; it is called before other threads exist.
    unsafe {
        libc::mallopt(libc::M_ARENA_MAX, n);
    }
    #[cfg(not(all(target_os = "linux", target_env = "gnu")))]
    let _ = n;
}

/// Returns freed heap memory to the system, on a short-lived thread named `karui-trim` that
/// first sleeps `after`. `malloc_trim` walks every arena under its lock, so it never runs on the
/// UI thread. Does nothing where the allocator is not glibc's. Best effort: if the thread can't be
/// spawned, it logs once and returns `None`; trimming is an optimisation, never a reason to panic
/// the UI thread.
pub fn trim_soon(after: Duration) -> Option<std::thread::JoinHandle<()>> {
    let spawned = std::thread::Builder::new()
        .name("karui-trim".into())
        .spawn(move || {
            std::thread::sleep(after);
            #[cfg(all(target_os = "linux", target_env = "gnu"))]
            // SAFETY: `malloc_trim` is safe to call from any thread at any time.
            unsafe {
                libc::malloc_trim(0);
            }
        });
    match spawned {
        Ok(handle) => Some(handle),
        Err(err) => {
            static LOGGED: std::sync::Once = std::sync::Once::new();
            LOGGED.call_once(|| eprintln!("karui: skipping malloc_trim, the trim thread did not start: {err}"));
            None
        }
    }
}
