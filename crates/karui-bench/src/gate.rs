use crate::stats::{median, p95};
use crate::{Condition, RunResult};
use std::fmt;

#[derive(Debug, Clone, Default)]
pub struct Summary {
    pub runs: usize,
    pub completed: usize,
    pub launch_ms: Option<f64>,
    pub json_ms: Option<f64>,
    pub sort_ms: Option<f64>,
    pub loop_ms: Option<f64>,
    pub frame_median_ms: Option<f64>,
    pub long_frames: usize,
    pub type_median_ms: Option<f64>,
    pub type_p95_ms: Option<f64>,
    pub mem_mb: Option<f64>,
    pub errors: u32,
}

pub fn summarize(runs: &[RunResult]) -> Summary {
    let done: Vec<&RunResult> = runs.iter().filter(|r| r.completed()).collect();
    let reports: Vec<_> = done.iter().filter_map(|r| r.report.as_ref()).collect();
    let med = |f: &dyn Fn(&crate::ProbeReport) -> f64| {
        median(&reports.iter().map(|p| f(p)).collect::<Vec<_>>())
    };
    let med_opt = |f: &dyn Fn(&crate::ProbeReport) -> Option<f64>| {
        median(&reports.iter().filter_map(|p| f(p)).collect::<Vec<_>>())
    };
    let frames: Vec<f64> = reports.iter().flat_map(|p| p.frame_ms.iter().copied()).collect();
    let types: Vec<f64> = reports.iter().flat_map(|p| p.type_ms.iter().copied()).collect();
    let long_frames = frames.iter().filter(|&&f| f > LONG_FRAME_MS).count();
    let mems: Vec<f64> = done.iter().filter_map(|r| r.mem_mb).collect();
    Summary {
        // Re-takes are recorded beside the runs; they are not runs of the gate.
        runs: runs.iter().filter(|r| r.counts).count(),
        completed: done.len(),
        launch_ms: med(&|p| p.grid_since_launch),
        json_ms: med_opt(&|p| p.json_ms),
        sort_ms: med_opt(&|p| p.sort_ms),
        loop_ms: med_opt(&|p| p.loop_ms),
        frame_median_ms: median(&frames),
        long_frames,
        type_median_ms: median(&types),
        type_p95_ms: p95(&types),
        mem_mb: median(&mems),
        errors: reports.iter().map(|p| p.errors).sum(),
    }
}

/// A scroll frame longer than this (1.5 x a 60 Hz frame, so vsync jitter around 16.7 ms does not
/// count) is a long frame.
pub const LONG_FRAME_MS: f64 = 25.0;
/// The report header's line for it.
pub const LONG_FRAME_DEFINITION: &str = "Long frames: scroll frame intervals over 25 ms (1.5 x 16.7 ms), summed over the runs";

/// Which gate to apply.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GateKind {
    /// Rustron's full parity gate: every measure.
    Parity,
    /// The spike gate (spec section 6): only launch and memory decide.
    Spike,
}

/// The spike needs this many completed runs per engine for its verdict to count.
pub const SPIKE_RUNS: usize = 6;
/// The spike's memory bound: KarUI at most this fraction of Electron.
pub const SPIKE_MEMORY_FRACTION: f64 = 0.5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Pass,
    Fail,
    /// Reported, does not gate.
    Info,
    /// Measured beside the gate, labelled "reported, not gating" (the interactive rows in M2;
    /// spec section 6's ship gate makes them gating in M5).
    Reported,
}

#[derive(Debug, Clone)]
pub struct Row {
    pub name: &'static str,
    pub karui: Option<f64>,
    pub electron: Option<f64>,
    pub outcome: Outcome,
    /// Not measured in this gate: shown as `n/a`.
    pub na: bool,
    /// Raw `karui / electron`, shown beside the result of the two gating rows.
    pub ratio: Option<f64>,
}

impl Row {
    pub fn pass(&self) -> bool {
        self.outcome == Outcome::Pass
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Go,
    NoGo,
    Incomplete,
}

impl fmt::Display for Verdict {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Verdict::Go => "GO",
            Verdict::NoGo => "NO-GO",
            Verdict::Incomplete => "INCOMPLETE (rerun)",
        })
    }
}

fn ratio(k: Option<f64>, e: Option<f64>) -> Option<f64> {
    match (k, e) {
        (Some(k), Some(e)) if e > 0.0 => Some(k / e),
        _ => None,
    }
}

fn launch_ok(k: &Summary, e: &Summary, tol: f64) -> bool {
    matches!((k.launch_ms, e.launch_ms), (Some(a), Some(b)) if a <= b * (1.0 + tol))
}

fn memory_ok(k: &Summary, e: &Summary) -> bool {
    matches!((k.mem_mb, e.mem_mb), (Some(a), Some(b)) if a <= SPIKE_MEMORY_FRACTION * b)
}

fn spike_complete(k: &Summary, e: &Summary) -> bool {
    k.completed == k.runs && e.completed == e.runs && k.runs >= SPIKE_RUNS && e.runs >= SPIKE_RUNS
}

/// The verdict. For the spike (spec section 6): `GO` only if the runs are complete and both
/// launch and memory pass. Incomplete runs make the numbers meaningless, so they are a rerun,
/// not a `NO-GO`.
pub fn verdict(kind: GateKind, k: &Summary, e: &Summary, tol: f64) -> Verdict {
    match kind {
        GateKind::Spike if !spike_complete(k, e) => Verdict::Incomplete,
        GateKind::Spike if launch_ok(k, e, tol) && memory_ok(k, e) => Verdict::Go,
        GateKind::Spike => Verdict::NoGo,
        GateKind::Parity => {
            let all = evaluate(kind, k, e, tol).iter().all(|r| r.outcome != Outcome::Fail);
            if all { Verdict::Go } else { Verdict::NoGo }
        }
    }
}

pub fn evaluate(kind: GateKind, k: &Summary, e: &Summary, tol: f64) -> Vec<Row> {
    let row = |name, kv: Option<f64>, ev: Option<f64>, pass: bool| Row {
        name,
        karui: kv,
        electron: ev,
        outcome: if pass { Outcome::Pass } else { Outcome::Fail },
        na: false,
        ratio: None,
    };
    let time = |name, kv: Option<f64>, ev: Option<f64>| {
        row(name, kv, ev, matches!((kv, ev), (Some(a), Some(b)) if a <= b * (1.0 + tol)))
    };
    let le = |name, kv: f64, ev: f64| row(name, Some(kv), Some(ev), kv <= ev);
    let completed = |pass: bool| row("completed runs", Some(k.completed as f64), Some(e.completed as f64), pass);
    match kind {
        GateKind::Parity => vec![
            completed(k.completed == k.runs && k.completed >= e.completed),
            time("launch to first screen (ms)", k.launch_ms, e.launch_ms),
            time("scroll frame median (ms)", k.frame_median_ms, e.frame_median_ms),
            le("long frames", k.long_frames as f64, e.long_frames as f64),
            time("typing median (ms)", k.type_median_ms, e.type_median_ms),
            time("typing p95 (ms)", k.type_p95_ms, e.type_p95_ms),
            time("JSON round trip (ms)", k.json_ms, e.json_ms),
            time("sort with localeCompare (ms)", k.sort_ms, e.sort_ms),
            time("plain loop (ms)", k.loop_ms, e.loop_ms),
            row(
                "memory (MB)",
                k.mem_mb,
                e.mem_mb,
                matches!((k.mem_mb, e.mem_mb), (Some(a), Some(b)) if a < b),
            ),
            le("JS errors", k.errors as f64, e.errors as f64),
        ],
        GateKind::Spike => {
            let na = |name| Row { name, karui: None, electron: None, outcome: Outcome::Info, na: true, ratio: None };
            let reported = |name, karui, electron| Row { name, karui, electron, outcome: Outcome::Reported, na: false, ratio: None };
            // No frames at all is missing, not zero long frames.
            let long = |s: &Summary| s.frame_median_ms.map(|_| s.long_frames as f64);
            vec![
                completed(spike_complete(k, e)),
                Row {
                    ratio: ratio(k.launch_ms, e.launch_ms),
                    ..row("launch to first screen (ms)", k.launch_ms, e.launch_ms, launch_ok(k, e, tol))
                },
                Row {
                    ratio: ratio(k.mem_mb, e.mem_mb),
                    ..row("memory (MB)", k.mem_mb, e.mem_mb, memory_ok(k, e))
                },
                Row {
                    outcome: Outcome::Info,
                    ..row("JS errors", Some(k.errors as f64), Some(e.errors as f64), true)
                },
                reported("scroll frame median (ms)", k.frame_median_ms, e.frame_median_ms),
                reported("long frames", long(k), long(e)),
                reported("typing median (ms)", k.type_median_ms, e.type_median_ms),
                reported("typing p95 (ms)", k.type_p95_ms, e.type_p95_ms),
                na("JSON round trip (ms)"),
                na("sort with localeCompare (ms)"),
                na("plain loop (ms)"),
            ]
        }
    }
}

pub fn render_markdown(rows: &[Row], header: &str, verdict: Verdict) -> String {
    format!("{header}\n\n{}\n**Verdict: {verdict}**\n", render_table(rows))
}

fn render_table(rows: &[Row]) -> String {
    let fmt = |v: Option<f64>| v.map_or("missing".to_string(), |x| format!("{x:.1}"));
    let mut s = String::from("| Measure | KarUI | Electron | Result |\n|---|---|---|---|\n");
    for row in rows {
        let (k, e) = if row.na { ("n/a".to_string(), "n/a".to_string()) } else { (fmt(row.karui), fmt(row.electron)) };
        let result = match (row.outcome, row.ratio) {
            (Outcome::Info, _) => "\u{2014}".to_string(),
            (Outcome::Reported, _) => "reported, not gating".to_string(),
            (o, r) => {
                let word = if o == Outcome::Pass { "PASS" } else { "FAIL" };
                match r {
                    Some(r) => format!("{word} (raw ratio {r:.3})"),
                    None => word.to_string(),
                }
            }
        };
        s.push_str(&format!("| {} | {k} | {e} | {result} |\n", row.name));
    }
    s
}

/// One condition's medians for both engines. `electron` is `None` for a KarUI-only run.
#[derive(Debug, Clone)]
pub struct ConditionSummary {
    pub condition: Condition,
    pub karui: Summary,
    pub electron: Option<Summary>,
}

/// One section's body: the table and the verdict (or KarUI's medians when there is no Electron).
fn section_body(c: &ConditionSummary, tol: f64, verdict_line: impl Fn(Verdict) -> String) -> String {
    match &c.electron {
        Some(e) => {
            let rows = evaluate(GateKind::Spike, &c.karui, e, tol);
            format!("{}\n{}\n", render_table(&rows), verdict_line(verdict(GateKind::Spike, &c.karui, e, tol)))
        }
        None => {
            let fmt = |v: Option<f64>| v.map_or("missing".to_string(), |x| format!("{x:.1}"));
            format!(
                "- KarUI launch median (ms): {}\n- KarUI memory median (MB): {}\n- Completed runs: {}/{}\n\nno verdict (KarUI only)\n",
                fmt(c.karui.launch_ms),
                fmt(c.karui.mem_mb),
                c.karui.completed,
                c.karui.runs
            )
        }
    }
}

/// The report's two sections. Warm gates; cold is reported beside it.
pub fn render_report(header: &str, warm: Option<&ConditionSummary>, cold: Option<&ConditionSummary>, tol: f64) -> String {
    let mut s = format!("{header}\n");
    if warm.is_none() {
        s.push_str("\ncold-only run: not the gate\n");
    }
    if let Some(w) = warm {
        s.push_str(&format!(
            "\n## Warm caches (gating)\n\n{}",
            section_body(w, tol, |v| format!("**Verdict (warm, gating): {v}**"))
        ));
    }
    if let Some(c) = cold {
        s.push_str(&format!(
            "\n## Cold caches (reported, not gating)\n\n{}",
            section_body(c, tol, |v| format!("Cold verdict (reported, not gating): {v}"))
        ));
    }
    s.push_str(INTERACTIVE_NOTE);
    s
}

/// How the interactive rows are measured, printed under the tables.
pub const INTERACTIVE_NOTE: &str = "
## Interactive rows (reported, not gating)

The scroll and typing rows are reported, not gating, in M2; spec section 6's ship gate makes them gating in M5. Memory is read on the untouched first screen; the scripted scroll and typing start 5 s after the first screen, after that reading (a drive that started earlier has its samples dropped). Both engines run the same script on the same nodes (HML's `data-bench` attributes):

- Scroll: 60 steps of 120 px on `[data-bench=grid-scroll]`, one step per frame, turning back at either end. Each sample is one step's frame interval. KarUI dispatches a real wheel event (`ScrollEvent`) at the container's centre and times the interval between successive GPUI frames (next-frame callbacks, which run at the start of each frame, so an interval spans one presented frame). Electron sets `scrollTop` from the page and times the interval between successive `requestAnimationFrame` callbacks.
- Long frames: scroll samples over 25 ms (1.5 x 16.7 ms, so 60 Hz vsync jitter does not count), summed over the runs.
- Window active (Runs table): whether the window had focus at every frame of the drive. Both engines are driven as a focused, foreground window, as a user scrolls and types: KarUI activates its window through GPUI (`Window::activate_window`, the platform's own activation) and waits until GPUI reports it active; Electron's probe asks the main process to `show()` and `focus()` its `BrowserWindow` and waits for `document.hasFocus()`. The headless cage seat has a virtual keyboard so that keyboard focus (which GPUI on Wayland counts as active) exists there as on a desktop. GPUI holds an inactive window to 30 fps.
- Typing: `valheim` into `[data-bench=game-search]`, one key every 120 ms. Each sample runs from the keystroke to the start of the frame after the first frame that draws the page's new value (two frames in all: the frame with the change, and the next frame proving it was presented). KarUI dispatches a real keystroke and waits for the page to answer with the new `value` (a full round trip through React on the renderer thread); Electron sets the input's value and dispatches an `input` event (React renders it before the next frame), then waits two `requestAnimationFrame` callbacks.

Known asymmetries, and which way each leans:

- Typing input path (favours Electron): Electron's sample starts at a synthetic `input` event set from the page, so it skips the keystroke, `keydown`, `beforeinput` and the text field's own handling; KarUI's starts at a real keystroke and includes all of that plus the cross-thread round trip to the page's React and back.
- Scroll input path (favours Electron, slightly): Electron sets `scrollTop` directly; KarUI's wheel event is hit-tested to the scroll container and routed like a user's wheel.
- Frame-start intervals (neutral): both engines time frame starts (GPUI next-frame callbacks, rAF), not presentation, so a frame that is slow to present after it starts shows up in the next interval.
- Frame source rate (favours KarUI on Linux, by about 0.7 ms a frame): in the headless cage session KarUI's frames come from cage's headless output at about 62.5 Hz (16.0 ms) while Chromium under Xwayland paces at 60 Hz (16.7 ms); on Windows both follow the display's 60 Hz.
";
