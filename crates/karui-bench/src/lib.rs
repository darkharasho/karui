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
}

impl ProbeReport {
    /// Folds the second (interactive) report into this first-screen one. `memory_read_at` is when
    /// the bench finished reading memory (ms since the Unix epoch): a drive that started before it
    /// would have disturbed that reading, so its samples are dropped.
    pub fn merge_interactive(&mut self, second: ProbeReport, memory_read_at: u128) {
        self.errors = self.errors.max(second.errors);
        match second.drive_start {
            Some(start) if start >= memory_read_at as f64 => {
                self.frame_ms = second.frame_ms;
                self.type_ms = second.type_ms;
                self.interactive_fail = second.interactive_fail.or(second.fail);
                self.window_active = second.window_active;
            }
            _ => {
                self.frame_ms.clear();
                self.type_ms.clear();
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
}

/// How `interactive_fail` starts when the second (interactive) report never came or could not be
/// read: such a run is re-run.
pub const NO_INTERACTIVE_REPORT: &str = "no interactive report";
/// A run with no probe report is re-run at most this many times.
pub const MAX_RETRIES: usize = 2;

/// Whether `r` produced no probe report: the first-screen report never came, or the interactive
/// one did not (a report that came with a failure inside it is kept as it is).
pub fn needs_retry(r: &RunResult) -> bool {
    match &r.report {
        None => true,
        Some(p) => r.timed_out || p.interactive_fail.as_deref().is_some_and(|f| f.starts_with(NO_INTERACTIVE_REPORT)),
    }
}

/// Runs `attempt` until it produces its probe reports, at most `1 + MAX_RETRIES` times. Returns
/// the last attempt and how many retries it took.
pub fn run_with_retries(mut attempt: impl FnMut() -> RunResult) -> (RunResult, usize) {
    let mut result = attempt();
    let mut retries = 0;
    while needs_retry(&result) && retries < MAX_RETRIES {
        retries += 1;
        result = attempt();
    }
    (result, retries)
}

/// The report's line on retries.
pub fn retries_line(karui: usize, electron: usize) -> String {
    format!(
        "\n- Retries (runs re-run because a probe report never came, at most {MAX_RETRIES} per run, warm-ups included): KarUI {karui}, Electron {electron}\n"
    )
}

fn yes() -> bool {
    true
}

pub use gate::{evaluate, render_markdown, render_report, summarize, verdict, ConditionSummary, GateKind, Outcome, Row, Summary, Verdict};
pub use warm::Condition;
