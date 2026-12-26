//! Bench statistics and gate rules for comparing KarUI with Electron.
pub mod gate;
#[cfg(target_os = "linux")]
pub mod headless;
pub mod isolation;
pub mod prepare;
pub mod proc_tree;
pub mod report_server;
pub mod stats;
pub mod warm;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Engine {
    Karui,
    Electron,
}

/// What an engine posts. The first report comes at the first screen: the spike gate only needs
/// its launch time and error count. With a [`DriveSpec`] a second report (`phase: "interactive"`)
/// follows after memory was read, with the scroll and typing samples; [`ProbeReport::merge_interactive`]
/// folds it into the first. The JS-speed fields come from the old parity probe only.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ProbeReport {
    pub engine: String,
    pub grid_since_launch: f64,
    pub grid_since_nav: Option<f64>,
    pub json_ms: Option<f64>,
    pub sort_ms: Option<f64>,
    pub loop_ms: Option<f64>,
    pub frame_ms: Vec<f64>,
    pub type_ms: Vec<f64>,
    pub errors: u32,
    pub fail: Option<String>,
    /// `"interactive"` on the second report.
    pub phase: Option<String>,
    /// When the scripted scroll started, in ms since the Unix epoch (the second report).
    pub drive_start: Option<f64>,
    /// Why the scroll or typing samples are missing or partial. Unlike `fail`, this does not make
    /// the run incomplete: launch and memory were measured before the drive began.
    pub interactive_fail: Option<String>,
    /// Whether the window had focus as the drive started (KarUI: GPUI's active window, which an
    /// inactive one is held to 30 fps without; Electron: `document.hasFocus()`).
    pub window_active: Option<bool>,
    /// KarUI only: what each frame of the drive cost (the second report).
    pub frame_profile: Vec<FrameProfile>,
    /// KarUI only: each timed key followed through the round trip (the second report).
    pub typing_trace: Vec<TypingTrace>,
}

/// One key of KarUI's typing trace, as `karui-host` posts it: ms after the keystroke (`key_at`:
/// after the first key). The renderer's stamps are missing without a renderer.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TypingTrace {
    pub key_at: f64,
    /// `None` where the host's probe never made the stamp ("missing" in the table).
    pub event_sent: Option<f64>,
    pub event_dequeued: Option<f64>,
    pub batch_sent: Option<f64>,
    pub batch_received: Option<f64>,
    pub batch_applied: Option<f64>,
    pub drawn: f64,
    pub presented: f64,
}

/// One frame of KarUI's profile, as `karui-host` posts it. Durations are in ms.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct FrameProfile {
    pub walk: f64,
    pub style: f64,
    pub build: f64,
    pub layout: f64,
    pub paint: f64,
    pub present: f64,
    /// Placing and reusing cached pieces (within build and layout).
    pub pieces: f64,
    pub pieces_rendered: u32,
    pub nodes_built: u32,
    pub styles_computed: u32,
    pub whole_tree_passes: u32,
    pub elements: u32,
    /// `"scroll"` or `"typing"`.
    pub phase: Option<String>,
}

impl ProbeReport {
    /// Folds the second (interactive) report into this first-screen one. `memory_read_at` is when
    /// the bench finished reading memory (ms since the Unix epoch): a drive that started before it
    /// would have disturbed that reading, so its samples are dropped.
    pub fn merge_interactive(&mut self, second: ProbeReport, memory_read_at: u128) {
        self.errors = self.errors.max(second.errors);
        match second.drive_start {
            // The probe failed outside its drive (its catch-all report has no drive start).
            None => {
                self.frame_ms.clear();
                self.type_ms.clear();
                self.frame_profile.clear();
                self.typing_trace.clear();
                self.interactive_fail = Some(format!(
                    "the interactive report failed: {}",
                    second.interactive_fail.or(second.fail).unwrap_or_else(|| "no drive start and no reason given".into())
                ));
            }
            Some(start) if start >= memory_read_at as f64 => {
                self.frame_ms = second.frame_ms;
                self.type_ms = second.type_ms;
                self.frame_profile = second.frame_profile;
                self.typing_trace = second.typing_trace;
                self.interactive_fail = second.interactive_fail.or(second.fail);
                self.window_active = second.window_active;
            }
            _ => {
                self.frame_ms.clear();
                self.type_ms.clear();
                self.frame_profile.clear();
                self.typing_trace.clear();
                self.interactive_fail = Some(format!(
                    "the drive started before memory was read (drive {:?}, memory read at {memory_read_at}); samples dropped",
                    second.drive_start
                ));
            }
        }
    }
}

/// What the scripted scroll and typing do, the same for both engines: KarUI reads it from the
/// `--bench-drive` file, the Electron probe from its config line.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DriveSpec {
    /// How long after the first screen the drive starts. Longer than the bench's memory settle
    /// (3 s) plus the reading, so memory is read on the untouched first screen.
    pub start_after_ms: u64,
    /// `data-bench` of the scroll container.
    pub scroll_target: String,
    pub scroll_steps: u32,
    /// One wheel step, in CSS px.
    pub scroll_px: f64,
    /// `data-bench` of the text input.
    pub type_target: String,
    pub type_text: String,
    /// One key every this many ms.
    pub key_interval_ms: u64,
    /// A keystroke whose text has not been drawn by then fails the typing samples.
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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunResult {
    pub engine: Engine,
    pub report: Option<ProbeReport>,
    pub mem_mb: Option<f64>,
    pub timed_out: bool,
    /// False when the engine did not use the prepared profile (`fetchedAt` changed), so the run
    /// measured something other than the fixture.
    #[serde(default = "yes")]
    pub fixture_used: bool,
    #[serde(default)]
    pub condition: Condition,
    /// How the engine's process ended on its own before the bench killed it, if it did.
    #[serde(default)]
    pub exited: Option<ExitInfo>,
    /// Why the run could not be done at all (spawn failure, an isolation guard, ...).
    #[serde(default)]
    pub error: Option<String>,
    /// False for an interactive re-take: recorded, never a gating run.
    #[serde(default = "yes")]
    pub counts: bool,
    /// What happened to this attempt (re-takes), shown in the Runs table.
    #[serde(default)]
    pub note: Option<String>,
}

/// An engine process's own exit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExitInfo {
    pub code: Option<i32>,
    /// The signal that ended it (Unix).
    pub signal: Option<i32>,
}

impl std::fmt::Display for ExitInfo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match (self.code, self.signal) {
            (Some(c), _) => write!(f, "exited with code {c}"),
            (None, Some(s)) => write!(f, "killed by signal {s}"),
            (None, None) => f.write_str("exited"),
        }
    }
}

impl RunResult {
    /// A gating run with nothing measured yet.
    pub fn new(engine: Engine, condition: Condition) -> RunResult {
        RunResult {
            engine,
            report: None,
            mem_mb: None,
            timed_out: false,
            fixture_used: true,
            condition,
            exited: None,
            error: None,
            counts: true,
            note: None,
        }
    }

    /// A run that could not be done: `error` says why. It counts, as a failed run.
    pub fn failed(engine: Engine, condition: Condition, error: String) -> RunResult {
        RunResult { timed_out: true, error: Some(error), ..RunResult::new(engine, condition) }
    }

    /// The process ended on its own with a non-zero code or a signal before the bench was done.
    pub fn crashed(&self) -> bool {
        self.exited.as_ref().is_some_and(|e| e.code != Some(0))
    }

    /// A gating run whose launch and memory count.
    pub fn completed(&self) -> bool {
        self.counts
            && !self.timed_out
            && self.fixture_used
            && self.error.is_none()
            && !self.crashed()
            && self.report.as_ref().is_some_and(|p| p.fail.is_none())
    }

    fn interactive_missing(&self) -> bool {
        self.report.as_ref().is_some_and(|p| p.interactive_fail.as_deref().is_some_and(|f| f.starts_with(NO_INTERACTIVE_REPORT)))
    }
}

/// How `interactive_fail` starts when the second (interactive) report never came or could not be
/// read.
pub const NO_INTERACTIVE_REPORT: &str = "no interactive report";
/// A run's interactive samples are re-taken at most this many times.
pub const MAX_RETRIES: usize = 2;

/// Whether `r` is re-taken: the engine ran normally (first-screen report, memory read, no crash,
/// no error) but the interactive report never came. Crashes, errors (isolation guards included)
/// and first-screen timeouts are failed runs and are never retried.
pub fn needs_retry(r: &RunResult) -> bool {
    r.completed() && r.interactive_missing()
}

/// Runs `attempt`; if [`needs_retry`], launches again (at most [`MAX_RETRIES`] times) only to
/// re-take the interactive samples. The first attempt stays the gating run, with its own launch
/// and memory; a re-take's samples move into it. Every attempt is returned, re-takes marked
/// `counts: false`, so all of them are recorded.
pub fn run_with_retries(mut attempt: impl FnMut() -> RunResult) -> Vec<RunResult> {
    let mut first = attempt();
    let mut all = Vec::new();
    if needs_retry(&first) {
        for k in 1..=MAX_RETRIES {
            let mut retake = attempt();
            retake.counts = false;
            let usable = !retake.crashed() && retake.error.is_none() && retake.report.is_some() && !retake.interactive_missing();
            retake.note = Some(format!("interactive re-take {k} for the run above; its launch and memory are not used"));
            if usable {
                let (from, to) = (retake.report.as_ref().unwrap(), first.report.as_mut().unwrap());
                to.frame_ms = from.frame_ms.clone();
                to.type_ms = from.type_ms.clone();
                to.frame_profile = from.frame_profile.clone();
                to.typing_trace = from.typing_trace.clone();
                to.window_active = from.window_active;
                to.interactive_fail = from.interactive_fail.clone();
                first.note = Some(format!("interactive samples from re-take {k} (no interactive report the first time)"));
            }
            all.push(retake);
            if usable {
                break;
            }
        }
    }
    all.insert(0, first);
    all
}

/// How many of `attempts` were re-takes.
pub fn retry_count(attempts: &[RunResult]) -> usize {
    attempts.iter().filter(|r| !r.counts).count()
}

/// The report's line on retries.
pub fn retries_line(karui: usize, electron: usize) -> String {
    format!(
        "\n- Interactive re-takes (a normal run whose interactive report never came is launched again, at most {MAX_RETRIES} times, only for its scroll and typing samples; its launch and memory stay the first run's; crashes, errors and first-screen timeouts are failed runs, never retried; warm-ups included): KarUI {karui}, Electron {electron}\n"
    )
}

fn yes() -> bool {
    true
}

pub use gate::{evaluate, render_markdown, render_report, summarize, verdict, ConditionSummary, GateKind, Outcome, Row, Summary, Verdict};
pub use warm::Condition;
