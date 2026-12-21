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

/// What an engine posts at the first screen. The spike gate only needs the launch time and the
/// error count; the scroll, typing and JS-speed fields come from the full parity probe, so they
/// are optional.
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

fn yes() -> bool {
    true
}

pub use gate::{evaluate, render_markdown, render_report, summarize, verdict, ConditionSummary, GateKind, Outcome, Row, Summary, Verdict};
pub use warm::Condition;
