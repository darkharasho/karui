use crate::stats::{median, p95};
use crate::{Condition, DriveSpec, Engine, FrameProfile, RunResult, TypingTrace};
use serde::{Deserialize, Serialize};
use std::fmt;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
// Committed baselines must still load after a field is added.
#[serde(default)]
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
    /// Completed runs whose scroll or typing samples are not the full set, or that say why not.
    pub partial_runs: usize,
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
    let spec = DriveSpec::default();
    let partial_runs = reports
        .iter()
        .filter(|p| {
            p.interactive_fail.is_some()
                || p.frame_ms.len() < spec.scroll_steps as usize
                || p.type_ms.len() < spec.type_text.chars().count()
        })
        .count();
    Summary {
        partial_runs,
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
    /// KarUI's full parity gate: every measure.
    Parity,
    /// The spike gate (spec section 6): only launch and memory decide.
    Spike,
    /// The M3 speed gate: launch, memory and the scroll and typing rows decide, with the owner's
    /// stopping rule for a speed row that half closed its gap.
    Speed,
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
    /// A missed speed row that closed at least half of its gap since the baseline.
    HalfGap,
}

impl Outcome {
    /// How the outcome of a gating row is printed.
    pub fn word(self) -> &'static str {
        match self {
            Outcome::Pass => "PASS",
            Outcome::Fail => "FAIL",
            Outcome::HalfGap => "HALF-GAP",
            Outcome::Info => "\u{2014}",
            Outcome::Reported => "reported, not gating",
        }
    }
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
    /// The speed gate's bar for this row, when it is not Electron's own number that says it.
    pub bar: Option<f64>,
    /// The speed gate's half-gap line, when a baseline gives one.
    pub half_line: Option<f64>,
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
    /// Speed gate: every missed row half closed its gap, and launch and memory pass.
    HalfGap,
}

impl fmt::Display for Verdict {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Verdict::Go => "GO",
            Verdict::NoGo => "NO-GO",
            Verdict::Incomplete => "INCOMPLETE (rerun)",
            Verdict::HalfGap => "HALF-GAP",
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
        GateKind::Speed => speed_verdict(k, e, None, tol),
    }
}

/// The rows of the speed gate that the stopping rule applies to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpeedRow {
    FrameMedian,
    LongFrames,
    TypeMedian,
    TypeP95,
    IdleCpu,
}

/// The idle-CPU bar, in percent of one core (spec goal 1).
pub const IDLE_CPU_BAR_PCT: f64 = 5.0;

impl SpeedRow {
    fn value(self, s: &Summary) -> Option<f64> {
        match self {
            SpeedRow::FrameMedian => s.frame_median_ms,
            // No frames at all is missing, not zero long frames.
            SpeedRow::LongFrames => s.frame_median_ms.map(|_| s.long_frames as f64),
            SpeedRow::TypeMedian => s.type_median_ms,
            SpeedRow::TypeP95 => s.type_p95_ms,
            SpeedRow::IdleCpu => None,
        }
    }
}

/// What KarUI must not exceed, given Electron's numbers on the same machine. NaN (which nothing
/// passes) when Electron has no number to compare with.
pub fn speed_bar(row: SpeedRow, electron: &Summary) -> f64 {
    if row == SpeedRow::IdleCpu {
        return IDLE_CPU_BAR_PCT;
    }
    let Some(e) = row.value(electron) else { return f64::NAN };
    match row {
        SpeedRow::LongFrames => (2.0 * e).max(5.0),
        SpeedRow::TypeP95 => e * 1.25,
        _ => e,
    }
}

/// What KarUI must be at or under to have closed half of its gap to the bar since the baseline
/// (A0: KarUI's number, and the bar from Electron's A0 number). `None` when there was no gap.
pub fn half_gap_line(karui_a0: f64, bar_a0: f64) -> Option<f64> {
    (karui_a0 > bar_a0).then(|| karui_a0 - (karui_a0 - bar_a0) / 2.0)
}

/// One speed row under the owner's stopping rule. Pass or fail is against this run's bar; a
/// missed row is a half-gap only with a baseline.
pub fn speed_outcome(karui_now: f64, bar_now: f64, karui_a0: Option<f64>, bar_a0: Option<f64>) -> Outcome {
    if karui_now <= bar_now {
        return Outcome::Pass;
    }
    match karui_a0.zip(bar_a0).and_then(|(k, b)| half_gap_line(k, b)) {
        // A bar that could not be computed (NaN) is missing data, not a gap to half close.
        Some(line) if !bar_now.is_nan() && karui_now <= line => Outcome::HalfGap,
        _ => Outcome::Fail,
    }
}

/// The speed gate's rows. `a0` is the baseline run's (KarUI, Electron), for the half-gap rule.
/// Launch and memory are hard rows: never a half-gap.
pub fn evaluate_speed(k: &Summary, e: &Summary, a0: Option<&(Summary, Summary)>, tol: f64) -> Vec<Row> {
    let spike = evaluate(GateKind::Spike, k, e, tol);
    // Completed runs, launch, memory and JS errors are the spike gate's rows.
    let mut rows: Vec<Row> = spike.into_iter().take(4).collect();
    for (name, row) in [
        ("scroll frame median (ms)", SpeedRow::FrameMedian),
        ("long frames", SpeedRow::LongFrames),
        ("typing median (ms)", SpeedRow::TypeMedian),
        ("typing p95 (ms)", SpeedRow::TypeP95),
    ] {
        let (karui, electron) = (row.value(k), row.value(e));
        let bar = speed_bar(row, e);
        let base = a0.map(|(ka, ea)| (row.value(ka), speed_bar(row, ea)));
        let (karui_a0, bar_a0) = (base.and_then(|b| b.0), base.map(|b| b.1).filter(|b| !b.is_nan()));
        rows.push(Row {
            name,
            karui,
            electron,
            outcome: speed_outcome(karui.unwrap_or(f64::NAN), bar, karui_a0, bar_a0),
            na: false,
            ratio: None,
            bar: Some(bar).filter(|b| !b.is_nan()),
            half_line: karui_a0.zip(bar_a0).and_then(|(k, b)| half_gap_line(k, b)),
        });
    }
    rows
}

/// The verdict over gating outcomes: any failure is `NO-GO`, else any half-gap is `HALF-GAP`.
/// The M3 close-out adds the idle-CPU outcome to the speed rows' with this.
pub fn verdict_of(outcomes: impl IntoIterator<Item = Outcome>) -> Verdict {
    let mut verdict = Verdict::Go;
    for o in outcomes {
        match o {
            Outcome::Fail => return Verdict::NoGo,
            Outcome::HalfGap => verdict = Verdict::HalfGap,
            _ => {}
        }
    }
    verdict
}

/// The speed gate's verdict. Incomplete runs are a rerun, as for the spike, and so are partial
/// scroll or typing samples: a missing sample is often the slowest one. A half-gap rests on the
/// baseline too, so a partial baseline gives none.
pub fn speed_verdict(k: &Summary, e: &Summary, a0: Option<&(Summary, Summary)>, tol: f64) -> Verdict {
    if !spike_complete(k, e) || k.partial_runs > 0 || e.partial_runs > 0 {
        return Verdict::Incomplete;
    }
    let partial_baseline = a0.is_some_and(|(k, e)| k.partial_runs > 0 || e.partial_runs > 0);
    match verdict_of(evaluate_speed(k, e, a0, tol).iter().map(|r| r.outcome)) {
        Verdict::HalfGap if partial_baseline => Verdict::Incomplete,
        verdict => verdict,
    }
}

/// The warm medians of both engines, written beside each report as `summary.json` and read back
/// by `--baseline`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BenchSummary {
    pub karui: Summary,
    pub electron: Summary,
}

pub fn evaluate(kind: GateKind, k: &Summary, e: &Summary, tol: f64) -> Vec<Row> {
    let row = |name, kv: Option<f64>, ev: Option<f64>, pass: bool| Row {
        name,
        karui: kv,
        electron: ev,
        outcome: if pass { Outcome::Pass } else { Outcome::Fail },
        na: false,
        ratio: None,
        bar: None,
        half_line: None,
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
            let na = |name| Row { na: true, outcome: Outcome::Info, ..row(name, None, None, true) };
            let reported = |name, karui, electron| Row { outcome: Outcome::Reported, ..row(name, karui, electron, true) };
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
        GateKind::Speed => evaluate_speed(k, e, None, tol),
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
        let word = row.outcome.word();
        let result = match (row.outcome, row.ratio, row.bar) {
            (Outcome::Info | Outcome::Reported, ..) => word.to_string(),
            (_, Some(r), _) => format!("{word} (raw ratio {r:.3})"),
            (_, None, Some(bar)) => match row.half_line {
                Some(line) => format!("{word} (bar {bar:.1}, half-gap line {line:.1})"),
                None => format!("{word} (bar {bar:.1})"),
            },
            (_, None, None) => word.to_string(),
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
fn section_body(
    kind: GateKind,
    c: &ConditionSummary,
    a0: Option<&(Summary, Summary)>,
    tol: f64,
    verdict_line: impl Fn(Verdict) -> String,
) -> String {
    match &c.electron {
        Some(e) => {
            let (rows, verdict) = match kind {
                GateKind::Speed => (evaluate_speed(&c.karui, e, a0, tol), speed_verdict(&c.karui, e, a0, tol)),
                _ => (evaluate(kind, &c.karui, e, tol), verdict(kind, &c.karui, e, tol)),
            };
            let mut table = render_table(&rows);
            let baseline = a0.map_or(0, |(k, e)| k.partial_runs + e.partial_runs);
            if kind == GateKind::Speed && c.karui.partial_runs + e.partial_runs + baseline > 0 {
                table.push_str(&format!(
                    "\nPartial interactive samples: KarUI {} run(s), Electron {}, baseline {}\n",
                    c.karui.partial_runs, e.partial_runs, baseline
                ));
            }
            format!("{table}\n{}\n", verdict_line(verdict))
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
    render_gate_report(GateKind::Spike, header, warm, cold, None, tol)
}

/// [`render_report`] for `kind`. `a0` is the speed gate's warm baseline, so it applies to the warm
/// section only.
pub fn render_gate_report(
    kind: GateKind,
    header: &str,
    warm: Option<&ConditionSummary>,
    cold: Option<&ConditionSummary>,
    a0: Option<&(Summary, Summary)>,
    tol: f64,
) -> String {
    let mut s = format!("{header}\n");
    if warm.is_none() {
        s.push_str("\ncold-only run: not the gate\n");
    }
    if let Some(w) = warm {
        s.push_str(&format!(
            "\n## Warm caches (gating)\n\n{}",
            section_body(kind, w, a0, tol, |v| format!("**Verdict (warm, gating): {v}**"))
        ));
    }
    if let Some(c) = cold {
        s.push_str(&format!(
            "\n## Cold caches (reported, not gating)\n\n{}",
            section_body(kind, c, None, tol, |v| format!("Cold verdict (reported, not gating): {v}"))
        ));
    }
    s.push_str(&interactive_note(kind));
    s
}

/// [`INTERACTIVE_NOTE`] under a heading that says whether the rows gate in this kind of run.
pub fn interactive_note(kind: GateKind) -> String {
    let (heading, intro) = match kind {
        GateKind::Speed => ("gating", "The scroll and typing rows are gating in this M3 speed gate, on warm runs."),
        GateKind::Spike | GateKind::Parity => (
            "reported, not gating",
            "The scroll and typing rows are reported, not gating, in M2; spec section 6's ship gate makes them gating in M5.",
        ),
    };
    format!("\n## Interactive rows ({heading})\n\n{intro} {INTERACTIVE_NOTE}")
}

/// The KarUI frame profile: what the warm runs' (else the cold runs') scroll and typing frames
/// cost, each value the median over the pooled frames. Empty when there are no profiles.
pub fn profile_table(runs: &[RunResult]) -> String {
    let pooled = |condition: Condition, phase: &str| -> Vec<&FrameProfile> {
        runs.iter()
            .filter(|r| r.engine == Engine::Karui && r.condition == condition && r.completed())
            .filter_map(|r| r.report.as_ref())
            .flat_map(|p| &p.frame_profile)
            .filter(|f| f.phase.as_deref() == Some(phase))
            .collect()
    };
    let Some((scroll, typing)) = [Condition::Warm, Condition::Cold]
        .into_iter()
        .map(|c| (pooled(c, "scroll"), pooled(c, "typing")))
        .find(|(s, t)| !s.is_empty() || !t.is_empty())
    else {
        return String::new();
    };
    let cell = |frames: &[&FrameProfile], part: fn(&FrameProfile) -> f64, decimals: usize| {
        median(&frames.iter().map(|f| part(f)).collect::<Vec<_>>()).map_or("missing".to_string(), |v| format!("{v:.decimals$}"))
    };
    let mut s = format!(
        "\n## Frame profile (KarUI, medians per frame)\n\n| Part | Scroll frames | Typing frames |\n|---|---|---|\n| frames | {} | {} |\n",
        scroll.len(),
        typing.len()
    );
    let parts: [(&str, fn(&FrameProfile) -> f64, usize); 12] = [
        ("walk (ms)", |f| f.walk, 2),
        ("style (ms)", |f| f.style, 2),
        ("build (ms)", |f| f.build, 2),
        ("layout (ms)", |f| f.layout, 2),
        ("paint (ms)", |f| f.paint, 2),
        ("present (ms)", |f| f.present, 2),
        ("of which pieces (ms)", |f| f.pieces, 2),
        ("pieces rendered", |f| f64::from(f.pieces_rendered), 0),
        ("nodes built", |f| f64::from(f.nodes_built), 0),
        ("styles computed", |f| f64::from(f.styles_computed), 0),
        ("whole-tree passes", |f| f64::from(f.whole_tree_passes), 0),
        ("elements", |f| f64::from(f.elements), 0),
    ];
    for (name, part, decimals) in parts {
        s.push_str(&format!("| {name} | {} | {} |\n", cell(&scroll, part, decimals), cell(&typing, part, decimals)));
    }
    s
}

/// Where KarUI's typing time goes, stage by stage: the warm runs' (else the cold runs') traced
/// keys, the first key of each run apart from the rest, each value the median over the pooled
/// keys. Empty when there are no traces.
pub fn typing_trace_table(runs: &[RunResult]) -> String {
    let pooled = |condition: Condition| -> Vec<&[TypingTrace]> {
        runs.iter()
            .filter(|r| r.engine == Engine::Karui && r.condition == condition && r.completed())
            .filter_map(|r| r.report.as_ref())
            .map(|p| p.typing_trace.as_slice())
            .filter(|t| !t.is_empty())
            .collect()
    };
    let Some(traces) = [Condition::Warm, Condition::Cold].into_iter().map(pooled).find(|t| !t.is_empty()) else {
        return String::new();
    };
    let first: Vec<&TypingTrace> = traces.iter().map(|t| &t[0]).collect();
    let later: Vec<&TypingTrace> = traces.iter().flat_map(|t| &t[1..]).collect();
    let cell = |keys: &[&TypingTrace], stage: fn(&TypingTrace) -> Option<f64>| {
        median(&keys.iter().filter_map(|t| stage(t)).collect::<Vec<_>>()).map_or("missing".to_string(), |v| format!("{v:.1}"))
    };
    let mut s = format!(
        "\n## Typing trace (KarUI, medians)\n\nms per stage of a key's round trip, each the median over the keys (so the stages add up to the sample only roughly). Without a renderer its two stamps are missing.\n\n| Stage | First key ({}) | Later keys ({}) |\n|---|---|---|\n",
        first.len(),
        later.len()
    );
    let stages: [(&str, fn(&TypingTrace) -> Option<f64>); 9] = [
        ("key to `input` sent (host)", |t| Some(t.event_sent)),
        ("queued until the page's dispatcher runs it", |t| Some(t.event_dequeued? - t.event_sent)),
        ("page: handlers, React, commit", |t| Some(t.batch_sent? - t.event_dequeued?)),
        ("batch transfer to the UI thread", |t| Some(t.batch_received - t.batch_sent?)),
        ("batch apply", |t| Some(t.batch_applied - t.batch_received)),
        ("wait for the drawing frame", |t| Some(t.drawn - t.batch_applied)),
        ("drawing frame to the next (sample end)", |t| Some(t.presented - t.drawn)),
        ("key to answer applied", |t| Some(t.batch_applied)),
        ("sample", |t| Some(t.presented)),
    ];
    for (name, stage) in stages {
        s.push_str(&format!("| {name} | {} | {} |\n", cell(&first, stage), cell(&later, stage)));
    }
    s
}

/// How the interactive rows are measured, printed under the tables.
pub const INTERACTIVE_NOTE: &str = "Memory is read on the untouched first screen; the scripted scroll and typing start 5 s after the first screen, after that reading (a drive that started earlier has its samples dropped). Both engines run the same script on the same nodes (HML's `data-bench` attributes):

- Scroll: 60 steps of 120 px on `[data-bench=grid-scroll]`, one step per frame, turning back at either end. Each sample is one step's frame interval. KarUI dispatches a real wheel event (`ScrollEvent`) at the container's centre and times the interval between successive GPUI frames (next-frame callbacks, which run at the start of each frame, so an interval spans one presented frame). Electron sets `scrollTop` from the page and times the interval between successive `requestAnimationFrame` callbacks.
- Long frames: scroll samples over 25 ms (1.5 x 16.7 ms, so 60 Hz vsync jitter does not count), summed over the runs.
- Window active (Runs table): whether the window had focus at every frame of the drive. Both engines are driven as a focused, foreground window, as a user scrolls and types: KarUI activates its window through GPUI (`Window::activate_window`, the platform's own activation) and waits until GPUI reports it active; Electron's probe asks the main process to `show()` and `focus()` its `BrowserWindow` and waits for `document.hasFocus()`. The headless cage seat has a virtual keyboard so that keyboard focus (which GPUI on Wayland counts as active) exists there as on a desktop. GPUI holds an inactive window to 30 fps.
- Typing: `valheim` into `[data-bench=game-search]`, one key every 120 ms. Both engines start each typing sample at a real keystroke and end it at the start of the frame after the first frame that draws the page's new value (two frames in all: the frame with the change, and the next frame); a key not drawn within 2 s fails the typing samples. Both engines keep their frames running for the whole typing phase, between keys too, from two frames before the first key: an idle engine answers new work with an immediate catch-up frame off its frame clock (Chromium's is stamped with the vsync before the key; an idle GPUI window on Wayland runs one at once from its parked frame loop), and the frame after it then comes at the next tick, which can end a sample under one frame after the key. With frames running, the drawing frame and the next are both ticks of the running clock. KarUI starts the clock on its main thread just before it dispatches the keystroke in its window (`Window::dispatch_keystroke`; no OS input queue) and reads frames in GPUI next-frame callbacks; a next-frame callback that asks for the next one keeps its frames running (frames with nothing to draw only tick, so they add no frame-profile rows); the drawn value is the page's answer (a full round trip through React on the renderer thread). Electron's main process presses the key over CDP (`Input.dispatchKeyEvent` through `webContents.debugger`, `keyDown` then `keyUp`) and the clock starts at the `keydown` event's `timeStamp`, which Chromium stamps when the browser process creates the event (under 1 ms after the page asks for the key, before the hop to the renderer); Chromium inserts the text and runs React's `input` handler, then the first `requestAnimationFrame` callback that finds the value is the start of the drawing frame and the next callback ends the sample; a `requestAnimationFrame` loop keeps its frames running. Without the loop (Linux A0), 34 of 42 Electron samples were under 16.7 ms, the lowest 3.6 ms, while Chromium's Event Timing put the change on screen up to 24 ms after the key; with it, in a Linux diagnostic run, the sample ended where Event Timing's presentation time did, within its 8 ms rounding. KarUI's samples were not under one frame either way (Linux, 28 samples each: lowest 20.3 ms without the loop, 19.7 ms with it).

Known asymmetries, and which way each leans:

- Scroll input path (favours Electron, slightly): Electron sets `scrollTop` directly; KarUI's wheel event is hit-tested to the scroll container and routed like a user's wheel.
- Frame-start intervals (neutral): both engines time frame starts (GPUI next-frame callbacks, rAF), not presentation, so a frame that is slow to present after it starts shows up in the next interval.
- Typing with frames running (neutral by construction; leans against Electron in real use): both engines keep frames running, so neither gets its idle catch-up frame. An idle Electron's catch-up frame may put a key on screen up to a vsync sooner than a running frame clock does (not measured: Event Timing reports nothing under 16 ms); KarUI's samples did not change measurably with the loop.
- Frame source rate (favours KarUI on Linux, by about 0.7 ms a frame): in the headless cage session KarUI's frames come from cage's headless output at about 62.5 Hz (16.0 ms) while Chromium under Xwayland paces at 60 Hz (16.7 ms); on Windows both follow the display's 60 Hz.
";
