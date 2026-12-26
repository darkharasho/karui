use karui_bench::gate::{half_gap_line, profile_table, typing_trace_table, render_gate_report, speed_bar, speed_outcome, speed_verdict, verdict_of, evaluate_speed, BenchSummary, SpeedRow};
use karui_bench::stats::{median, p95};
use karui_bench::*;

fn rep(frames: Vec<f64>, types: Vec<f64>) -> ProbeReport {
    ProbeReport {
        engine: "karui".into(),
        grid_since_launch: 100.0,
        grid_since_nav: Some(50.0),
        json_ms: Some(1.0),
        sort_ms: Some(1.0),
        loop_ms: Some(1.0),
        frame_ms: frames,
        type_ms: types,
        errors: 0,
        ..Default::default()
    }
}

fn run(report: Option<ProbeReport>, timed_out: bool) -> RunResult {
    RunResult { report, mem_mb: Some(100.0), timed_out, ..RunResult::new(Engine::Karui, Condition::Cold) }
}

#[allow(clippy::too_many_arguments)]
fn sum(launch: f64, json: f64, sort: f64, lp: f64, fr: f64, tm: f64, tp: f64, mem: f64) -> Summary {
    Summary {
        runs: 6,
        completed: 6,
        launch_ms: Some(launch),
        json_ms: Some(json),
        sort_ms: Some(sort),
        loop_ms: Some(lp),
        frame_median_ms: Some(fr),
        long_frames: 0,
        type_median_ms: Some(tm),
        type_p95_ms: Some(tp),
        mem_mb: Some(mem),
        errors: 0,
        partial_runs: 0,
    }
}

fn row<'a>(rows: &'a [Row], name: &str) -> &'a Row {
    rows.iter().find(|r| r.name == name).unwrap()
}

#[test]
fn median_odd_even() {
    assert_eq!(median(&[3., 1., 2.]), Some(2.0));
    assert_eq!(median(&[1., 2., 3., 4.]), Some(2.5));
    assert_eq!(median(&[]), None);
}

#[test]
fn p95_nearest_rank() {
    let xs: Vec<f64> = (1..=100).map(|x| x as f64).collect();
    assert_eq!(p95(&xs), Some(95.0));
    assert_eq!(p95(&[10.0]), Some(10.0));
    let ys: Vec<f64> = (1..=14).map(|x| x as f64).collect();
    assert_eq!(p95(&ys), Some(14.0));
    assert_eq!(p95(&[]), None);
}

#[test]
fn parity_numbers_reproduce_known_verdicts() {
    let r = sum(379.0, 57.0, 5.35, 64.0, 8.3, 11.9, 19.6, 500.0);
    let e = sum(544.0, 35.5, 2.1, 78.5, 8.3, 14.65, 16.0, 365.0);
    let rows = evaluate(GateKind::Parity, &r, &e, 0.05);
    assert_eq!(rows.len(), 11);
    for n in [
        "launch to first screen (ms)",
        "scroll frame median (ms)",
        "long frames",
        "typing median (ms)",
        "plain loop (ms)",
        "completed runs",
        "JS errors",
    ] {
        assert!(row(&rows, n).pass(), "{n} should pass");
    }
    for n in ["typing p95 (ms)", "JSON round trip (ms)", "sort with localeCompare (ms)", "memory (MB)"] {
        assert!(!row(&rows, n).pass(), "{n} should fail");
    }
}

#[test]
fn tolerance_edges() {
    let e = sum(544.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 376.0);
    let mut r = e.clone();
    r.launch_ms = Some(571.0);
    assert!(row(&evaluate(GateKind::Parity, &r, &e, 0.05), "launch to first screen (ms)").pass());
    r.launch_ms = Some(572.0);
    assert!(!row(&evaluate(GateKind::Parity, &r, &e, 0.05), "launch to first screen (ms)").pass());
    r.mem_mb = Some(376.0);
    assert!(!row(&evaluate(GateKind::Parity, &r, &e, 0.05), "memory (MB)").pass());
}

#[test]
fn failed_karui_run_fails_gate() {
    let e = sum(1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0);
    let mut r = e.clone();
    r.completed = 5;
    assert!(!row(&evaluate(GateKind::Parity, &r, &e, 0.05), "completed runs").pass());
}

#[test]
fn missing_typing_is_fail_not_panic() {
    let runs = vec![run(Some(rep(vec![8.0; 4], vec![])), false); 3];
    let s = summarize(&runs);
    assert_eq!(s.completed, 3);
    assert_eq!(s.type_median_ms, None);
    let rows = evaluate(GateKind::Parity, &s, &s, 0.05);
    assert!(!row(&rows, "typing median (ms)").pass());
    assert!(!row(&rows, "typing p95 (ms)").pass());
    let md = render_markdown(&rows, "hdr", Verdict::NoGo);
    for line in md.lines().filter(|l| l.contains("typing")) {
        assert!(line.contains("missing"), "{line}");
        assert!(line.contains("FAIL"), "{line}");
    }
    assert!(md.starts_with("hdr\n\n| Measure | KarUI | Electron | Result |"));
}

#[test]
fn summarize_pools_and_counts() {
    let runs = vec![
        run(Some(rep(vec![8., 8., 8., 30.], vec![1.0])), false),
        run(Some(rep(vec![8., 8., 8., 8.], vec![3.0])), false),
        run(Some(rep(vec![8.0], vec![])), true),
    ];
    let s = summarize(&runs);
    assert_eq!((s.runs, s.completed), (3, 2));
    assert_eq!(s.long_frames, 1);
    assert_eq!(s.frame_median_ms, Some(8.0));
    assert_eq!(s.type_median_ms, Some(2.0));
}

#[test]
fn probe_report_json_keys() {
    let j = r#"{"engine":"electron","gridSinceLaunch":1.5,"gridSinceNav":2.5,"jsonMs":3.0,
        "sortMs":4.0,"loopMs":5.0,"frameMs":[8.0],"typeMs":[9.0],"errors":2,"fail":null}"#;
    let p: ProbeReport = serde_json::from_str(j).unwrap();
    assert_eq!(p.grid_since_launch, 1.5);
    assert_eq!(p.json_ms, Some(3.0));
    assert_eq!(p.errors, 2);
    assert!(p.fail.is_none());
    let out = serde_json::to_value(&p).unwrap();
    assert!(out["fail"].is_null() && out.get("typeMs").is_some());
    assert_eq!(serde_json::to_string(&Engine::Karui).unwrap(), "\"karui\"");
}

// The spike gate (spec section 6).

fn spike(launch: f64, mem: f64, errors: u32, completed: usize) -> Summary {
    Summary { runs: 6, completed, launch_ms: Some(launch), mem_mb: Some(mem), errors, ..Default::default() }
}

fn spike_row(k: &Summary, e: &Summary, name: &str) -> Row {
    row(&evaluate(GateKind::Spike, k, e, 0.05), name).clone()
}

#[test]
fn spike_memory_needs_half() {
    let e = spike(500.0, 350.0, 0, 6);
    assert!(!spike_row(&spike(500.0, 180.0, 0, 6), &e, "memory (MB)").pass());
    assert!(spike_row(&spike(500.0, 170.0, 0, 6), &e, "memory (MB)").pass());
    // exactly half passes: the bound is "<= 50%"
    assert!(spike_row(&spike(500.0, 175.0, 0, 6), &e, "memory (MB)").pass());
}

#[test]
fn spike_launch_tolerance() {
    let e = spike(500.0, 350.0, 0, 6);
    assert!(spike_row(&spike(520.0, 170.0, 0, 6), &e, "launch to first screen (ms)").pass());
    assert!(spike_row(&spike(525.0, 170.0, 0, 6), &e, "launch to first screen (ms)").pass());
    assert!(!spike_row(&spike(530.0, 170.0, 0, 6), &e, "launch to first screen (ms)").pass());
}

#[test]
fn spike_prints_raw_ratios() {
    let (k, e) = (spike(530.0, 170.0, 0, 6), spike(500.0, 350.0, 0, 6));
    let rows = evaluate(GateKind::Spike, &k, &e, 0.05);
    let md = render_markdown(&rows, "hdr", verdict(GateKind::Spike, &k, &e, 0.05));
    assert!(md.contains("| launch to first screen (ms) | 530.0 | 500.0 | FAIL (raw ratio 1.060) |"), "{md}");
    assert!(md.contains("| memory (MB) | 170.0 | 350.0 | PASS (raw ratio 0.486) |"), "{md}");
}

#[test]
fn spike_verdict_go_only_if_all_pass() {
    let e = spike(500.0, 350.0, 0, 6);
    let v = |k: &Summary, e: &Summary| verdict(GateKind::Spike, k, e, 0.05);
    // JS errors are reported, they do not gate
    assert_eq!(v(&spike(500.0, 170.0, 3, 6), &e), Verdict::Go);
    assert_eq!(v(&spike(500.0, 200.0, 0, 6), &e), Verdict::NoGo);
    assert_eq!(v(&spike(600.0, 170.0, 0, 6), &e), Verdict::NoGo);
    assert_eq!(v(&spike(500.0, 170.0, 0, 5), &e), Verdict::Incomplete);
    assert_eq!(v(&spike(500.0, 170.0, 0, 6), &spike(500.0, 350.0, 0, 5)), Verdict::Incomplete);
    assert_eq!(Verdict::Go.to_string(), "GO");
    assert_eq!(Verdict::NoGo.to_string(), "NO-GO");
    assert_eq!(Verdict::Incomplete.to_string(), "INCOMPLETE (rerun)");
    // incomplete beats a failing number: the numbers do not count yet
    assert_eq!(v(&spike(900.0, 900.0, 0, 5), &e), Verdict::Incomplete);
}

#[test]
fn spike_missing_numbers_do_not_go() {
    let k = Summary { runs: 6, completed: 6, ..Default::default() };
    let e = spike(500.0, 350.0, 0, 6);
    assert_eq!(verdict(GateKind::Spike, &k, &e, 0.05), Verdict::NoGo);
}

#[test]
fn spike_shows_na_for_js_speed() {
    let (k, e) = (spike(500.0, 170.0, 3, 6), spike(500.0, 350.0, 0, 6));
    let rows = evaluate(GateKind::Spike, &k, &e, 0.05);
    let md = render_markdown(&rows, "hdr", Verdict::Go);
    assert!(md.contains("| plain loop (ms) | n/a | n/a | \u{2014} |\n"), "{md}");
    assert!(md.contains("| JS errors | 3.0 | 0.0 | \u{2014} |\n"), "{md}");
    assert!(md.contains("**Verdict: GO**"), "{md}");
}

#[test]
fn run_that_ignored_the_fixture_is_not_completed() {
    let mut bad = run(Some(rep(vec![], vec![])), false);
    bad.fixture_used = false;
    let s = summarize(&[bad, run(Some(rep(vec![], vec![])), false)]);
    assert_eq!((s.runs, s.completed), (2, 1));
}

#[test]
fn spike_complete_uses_runs() {
    let e = spike(500.0, 350.0, 0, 6);
    let at = |runs: usize, completed: usize| Summary { runs, completed, ..spike(500.0, 170.0, 0, 6) };
    let v = |k: &Summary, e: &Summary| verdict(GateKind::Spike, k, e, 0.05);
    assert_eq!(v(&at(6, 6), &e), Verdict::Go);
    assert_eq!(v(&at(7, 7), &Summary { runs: 7, completed: 7, ..e.clone() }), Verdict::Go);
    assert_eq!(v(&at(7, 6), &e), Verdict::Incomplete);
    assert_eq!(v(&at(5, 5), &Summary { runs: 5, completed: 5, ..e.clone() }), Verdict::Incomplete);
}

fn cs(condition: Condition, k: Summary, e: Option<Summary>) -> ConditionSummary {
    ConditionSummary { condition, karui: k, electron: e }
}

#[test]
fn report_gates_on_warm() {
    let e = spike(500.0, 350.0, 0, 6);
    let warm = cs(Condition::Warm, spike(500.0, 170.0, 0, 6), Some(e.clone()));
    let cold = cs(Condition::Cold, spike(900.0, 260.0, 0, 6), Some(e));
    let md = render_report("hdr", Some(&warm), Some(&cold), 0.05);
    assert!(md.starts_with("hdr"), "{md}");
    assert!(md.contains("## Warm caches (gating)"), "{md}");
    assert!(md.contains("**Verdict (warm, gating): GO**"), "{md}");
    assert!(md.contains("## Cold caches (reported, not gating)"), "{md}");
    assert!(md.contains("Cold verdict (reported, not gating): NO-GO"), "{md}");
    assert!(md.find("## Warm").unwrap() < md.find("## Cold").unwrap());
}

#[test]
fn report_without_electron_has_no_verdict() {
    let warm = cs(Condition::Warm, spike(512.0, 171.0, 0, 6), None);
    let md = render_report("hdr", Some(&warm), None, 0.05);
    assert!(md.contains("no verdict (KarUI only)"), "{md}");
    assert!(md.contains("512.0") && md.contains("171.0"), "{md}");
    assert!(!md.contains("Verdict (warm, gating): "), "{md}");
}

#[test]
fn cold_only_is_not_the_gate() {
    let e = spike(500.0, 350.0, 0, 6);
    let cold = cs(Condition::Cold, spike(500.0, 170.0, 0, 6), Some(e));
    let md = render_report("hdr", None, Some(&cold), 0.05);
    assert!(md.contains("cold-only run: not the gate"), "{md}");
    assert!(!md.contains("(warm, gating)"), "{md}");
}

#[test]
fn run_result_without_condition_reads_as_cold() {
    let line = r#"{"engine":"karui","report":null,"mem_mb":1.5,"timed_out":false,"fixture_used":true}"#;
    let r: RunResult = serde_json::from_str(line).unwrap();
    assert_eq!(r.condition, Condition::Cold);
    let out = serde_json::to_value(Condition::Warm).unwrap();
    assert_eq!(out, "warm");
}

// The interactive rows (Task 22): reported beside the spike gate, never deciding it.

#[test]
fn interactive_rows_present_when_probe_has_samples() {
    // One long frame (> 25 ms) per run, six runs.
    let runs = vec![run(Some(rep(vec![16.0, 16.5, 16.6, 40.0], vec![20.0, 30.0, 25.0])), false); 6];
    let mut k = summarize(&runs);
    assert_eq!(k.frame_median_ms, Some(16.55));
    assert_eq!(k.long_frames, 6);
    assert_eq!(k.type_median_ms, Some(25.0));
    assert_eq!(k.type_p95_ms, Some(30.0));
    k.mem_mb = Some(170.0);
    // Electron is faster on every interactive row: the spike verdict still only looks at launch
    // and memory.
    let e = Summary {
        frame_median_ms: Some(8.0),
        long_frames: 0,
        type_median_ms: Some(10.0),
        type_p95_ms: Some(12.0),
        ..spike(200.0, 350.0, 0, 6)
    };
    let rows = evaluate(GateKind::Spike, &k, &e, 0.05);
    for name in ["scroll frame median (ms)", "long frames", "typing median (ms)", "typing p95 (ms)"] {
        let r = row(&rows, name);
        assert!(!r.na, "{name} is measured now");
        assert_eq!(r.outcome, Outcome::Reported, "{name}");
    }
    assert_eq!(row(&rows, "long frames").karui, Some(6.0));
    assert_eq!(row(&rows, "long frames").electron, Some(0.0));
    let md = render_markdown(&rows, "hdr", verdict(GateKind::Spike, &k, &e, 0.05));
    assert!(md.contains("| scroll frame median (ms) | 16.6 | 8.0 | reported, not gating |"), "{md}");
    assert!(md.contains("| long frames | 6.0 | 0.0 | reported, not gating |"), "{md}");
    assert!(md.contains("| typing median (ms) | 25.0 | 10.0 | reported, not gating |"), "{md}");
    assert!(md.contains("| typing p95 (ms) | 30.0 | 12.0 | reported, not gating |"), "{md}");
    // The JS speed rows stay unmeasured in the whole-app bench.
    assert!(md.contains("| JSON round trip (ms) | n/a | n/a | \u{2014} |"), "{md}");
    assert_eq!(verdict(GateKind::Spike, &k, &e, 0.05), Verdict::Go);
}

#[test]
fn interactive_rows_without_samples_are_missing_not_zero() {
    let (k, e) = (spike(500.0, 170.0, 0, 6), spike(500.0, 350.0, 0, 6));
    let md = render_markdown(&evaluate(GateKind::Spike, &k, &e, 0.05), "hdr", Verdict::Go);
    assert!(md.contains("| long frames | missing | missing | reported, not gating |"), "{md}");
    assert!(md.contains("| typing p95 (ms) | missing | missing | reported, not gating |"), "{md}");
}

#[test]
fn interactive_report_merges_into_the_first_screen_report() {
    let mut first: ProbeReport = serde_json::from_str(r#"{"engine":"karui","gridSinceLaunch":500,"errors":0}"#).unwrap();
    let second: ProbeReport = serde_json::from_str(
        r#"{"engine":"karui","phase":"interactive","driveStart":2000,"windowActive":false,"frameMs":[16.6,16.7],"typeMs":[30.0],"errors":1}"#,
    )
    .unwrap();
    first.merge_interactive(second.clone(), 1500);
    assert_eq!(first.grid_since_launch, 500.0, "the launch stays the first screen's");
    assert_eq!((first.frame_ms.len(), first.type_ms.len(), first.errors), (2, 1, 1));
    assert!(first.fail.is_none() && first.interactive_fail.is_none());
    assert_eq!(first.window_active, Some(false));

    // A drive that started before memory was read would have disturbed the reading: its samples
    // are dropped and the run says why (the run itself still counts for launch and memory).
    let mut early: ProbeReport = serde_json::from_str(r#"{"engine":"karui","gridSinceLaunch":500,"errors":0}"#).unwrap();
    early.merge_interactive(second, 2500);
    assert!(early.frame_ms.is_empty() && early.type_ms.is_empty());
    assert!(early.interactive_fail.as_deref().is_some_and(|f| f.contains("before memory")), "{early:?}");
    assert!(early.fail.is_none());
}

#[test]
fn drive_spec_has_the_brief_values() {
    let spec = DriveSpec::default();
    assert_eq!((spec.scroll_steps, spec.scroll_px), (60, 120.0));
    assert_eq!((spec.type_text.as_str(), spec.key_interval_ms), ("valheim", 120));
    assert_eq!((spec.scroll_target.as_str(), spec.type_target.as_str()), ("grid-scroll", "game-search"));
    let json = serde_json::to_value(&spec).unwrap();
    for key in ["startAfterMs", "scrollTarget", "scrollSteps", "scrollPx", "typeTarget", "typeText", "keyIntervalMs", "frameTimeoutMs"] {
        assert!(json.get(key).is_some(), "{key} in {json}");
    }
}

#[test]
fn long_frames_are_over_25_ms_not_vsync_jitter() {
    assert_eq!(gate::LONG_FRAME_MS, 25.0);
    // 16.7-16.99 ms is a 60 Hz frame with jitter; only a missed frame counts.
    let runs = vec![run(Some(rep(vec![16.71, 16.99, 24.9, 25.0, 25.1, 40.0], vec![])), false)];
    assert_eq!(summarize(&runs).long_frames, 2);
    assert!(gate::LONG_FRAME_DEFINITION.contains("25 ms"), "{}", gate::LONG_FRAME_DEFINITION);
}

// Retries (controller ruling): only a run whose engine ran normally but sent no interactive report
// is re-taken, and only for its interactive samples; the original launch and memory stay the gate's.

fn with_interactive(mut r: RunResult, frames: Vec<f64>, fail: Option<&str>) -> RunResult {
    let p = r.report.as_mut().unwrap();
    p.frame_ms = frames;
    p.type_ms = vec![20.0];
    p.interactive_fail = fail.map(str::to_owned);
    r
}

fn no_interactive() -> RunResult {
    let mut r = run(Some(rep(vec![], vec![])), false);
    r.report.as_mut().unwrap().interactive_fail = Some(format!("{NO_INTERACTIVE_REPORT} within 30s"));
    r
}

#[test]
fn only_a_normal_run_without_an_interactive_report_is_retried() {
    let ok = run(Some(rep(vec![16.0], vec![20.0])), false);
    assert!(!needs_retry(&ok));
    assert!(needs_retry(&no_interactive()));
    // A report that came with a failure inside it is kept as it is.
    assert!(!needs_retry(&with_interactive(ok.clone(), vec![], Some("typing: keystroke 3 not drawn"))));
    // No first-screen report: a failed run, as before, never retried.
    assert!(!needs_retry(&run(None, true)));
}

#[test]
fn crash_or_nonzero_exit_is_not_retried_and_counts_failed() {
    for exit in [ExitInfo { code: Some(3), signal: None }, ExitInfo { code: None, signal: Some(11) }] {
        let mut crashed = no_interactive();
        crashed.exited = Some(exit.clone());
        assert!(crashed.crashed(), "{exit:?}");
        assert!(!crashed.completed());
        assert!(!needs_retry(&crashed), "{exit:?}");
        let mut tries = 0;
        let attempts = run_with_retries(|| {
            tries += 1;
            crashed.clone()
        });
        assert_eq!((tries, attempts.len()), (1, 1));
        let s = summarize(&attempts);
        assert_eq!((s.runs, s.completed), (1, 0), "a crash is a failed run");
    }
    // A clean exit (code 0) before the bench was done is a normal end, not a crash.
    let mut clean = run(Some(rep(vec![16.0], vec![20.0])), false);
    clean.exited = Some(ExitInfo { code: Some(0), signal: None });
    assert!(!clean.crashed() && clean.completed());
}

#[test]
fn guard_err_is_not_retried() {
    let guard = RunResult::failed(Engine::Karui, Condition::Warm, "isolation: XDG_CACHE_HOME is not set for the launch".into());
    assert!(!needs_retry(&guard));
    let mut tries = 0;
    let attempts = run_with_retries(|| {
        tries += 1;
        guard.clone()
    });
    assert_eq!(tries, 1);
    assert_eq!(attempts[0].error.as_deref(), Some("isolation: XDG_CACHE_HOME is not set for the launch"));
    assert!(!attempts[0].completed());
}

#[test]
fn interactive_only_retry_keeps_the_original_gating_sample() {
    let mut original = no_interactive();
    original.mem_mb = Some(150.0);
    original.report.as_mut().unwrap().grid_since_launch = 480.0;
    let mut retake = with_interactive(run(Some(rep(vec![], vec![])), false), vec![16.0, 16.5], None);
    retake.mem_mb = Some(999.0);
    retake.report.as_mut().unwrap().grid_since_launch = 9999.0;
    let mut queue = vec![retake, original];
    let attempts = run_with_retries(|| queue.pop().unwrap());
    assert_eq!(attempts.len(), 2);
    let kept = &attempts[0];
    assert!(kept.counts && kept.completed());
    assert_eq!(kept.mem_mb, Some(150.0), "the original memory sample stays");
    assert_eq!(kept.report.as_ref().unwrap().grid_since_launch, 480.0, "the original launch sample stays");
    assert_eq!(kept.report.as_ref().unwrap().frame_ms, vec![16.0, 16.5], "only the interactive samples are re-taken");
    assert!(kept.report.as_ref().unwrap().interactive_fail.is_none());
    assert!(kept.note.as_deref().is_some_and(|n| n.contains("re-take")), "{:?}", kept.note);
    let s = summarize(&attempts);
    assert_eq!((s.runs, s.completed), (1, 1), "the re-take is not a gating run");
    assert_eq!(s.launch_ms, Some(480.0));
    assert_eq!(s.mem_mb, Some(150.0));
}

#[test]
fn discarded_attempts_are_recorded() {
    let mut tries = 0;
    let attempts = run_with_retries(|| {
        tries += 1;
        no_interactive()
    });
    assert_eq!((tries, attempts.len(), MAX_RETRIES), (3, 3, 2), "every attempt is returned, to be written out");
    assert!(attempts[0].counts);
    for a in &attempts[1..] {
        assert!(!a.counts);
        assert!(a.note.as_deref().is_some_and(|n| n.contains("not used")), "{:?}", a.note);
    }
    // Recorded in runs.jsonl form, and the reason survives the round trip.
    let line = serde_json::to_string(&attempts[1]).unwrap();
    let back: RunResult = serde_json::from_str(&line).unwrap();
    assert!(!back.counts && back.note == attempts[1].note);
    assert_eq!(retry_count(&attempts), 2);
    assert_eq!(summarize(&attempts).runs, 1);
}

#[test]
fn a_probe_error_in_the_drive_is_reported_as_itself() {
    let mut first: ProbeReport = serde_json::from_str(r#"{"engine":"electron","gridSinceLaunch":500,"errors":0}"#).unwrap();
    // What the probe's catch-all posts when interactive() throws: no driveStart, a `fail`.
    let thrown: ProbeReport = serde_json::from_str(r#"{"engine":"electron","fail":"TypeError: x is null","frameMs":[],"typeMs":[]}"#).unwrap();
    first.merge_interactive(thrown, 1500);
    let why = first.interactive_fail.unwrap();
    assert!(why.contains("TypeError: x is null") && !why.contains("before memory"), "{why}");
}

#[test]
fn retries_are_stated_per_engine() {
    let line = retries_line(0, 3);
    assert!(line.contains("KarUI 0") && line.contains("Electron 3"), "{line}");
}

#[test]
fn interactive_note_says_both_engines_type_real_keys() {
    let note = gate::INTERACTIVE_NOTE;
    assert!(note.contains("Both engines start each typing sample at a real keystroke"), "{note}");
    assert!(!note.lines().any(|l| l.starts_with("- Typing") && l.contains("favours Electron")), "{note}");
}

// The M3 speed gate (Task 3).

fn speed(launch: f64, mem: f64, frame: f64, long: usize, tm: f64, tp: f64) -> Summary {
    Summary {
        runs: 6,
        completed: 6,
        launch_ms: Some(launch),
        mem_mb: Some(mem),
        frame_median_ms: Some(frame),
        long_frames: long,
        type_median_ms: Some(tm),
        type_p95_ms: Some(tp),
        ..Default::default()
    }
}

#[test]
fn speed_bar_long_frames_is_twice_electron_or_five() {
    let e = |n| speed(500.0, 350.0, 16.7, n, 17.0, 34.1);
    assert_eq!(speed_bar(SpeedRow::LongFrames, &e(1)), 5.0);
    assert_eq!(speed_bar(SpeedRow::LongFrames, &e(4)), 8.0);
}

#[test]
fn speed_bar_typing_p95_is_electron_times_1_25() {
    let e = speed(500.0, 350.0, 16.7, 0, 17.0, 34.1);
    assert!((speed_bar(SpeedRow::TypeP95, &e) - 42.625).abs() < 1e-9);
    assert_eq!(speed_bar(SpeedRow::FrameMedian, &e), 16.7);
    assert_eq!(speed_bar(SpeedRow::TypeMedian, &e), 17.0);
    assert_eq!(speed_bar(SpeedRow::IdleCpu, &e), 5.0);
    // Nothing from Electron to compare with: no bar, so nothing can pass it.
    assert!(speed_bar(SpeedRow::TypeP95, &Summary::default()).is_nan());
    assert!(speed_bar(SpeedRow::LongFrames, &Summary::default()).is_nan());
}

#[test]
fn half_gap_is_measured_from_the_a0_baseline() {
    let line = half_gap_line(63.8, 17.8).unwrap();
    assert!((line - 40.8).abs() < 1e-9, "{line}");
    let at = |now| speed_outcome(now, 18.0, Some(63.8), Some(17.8));
    assert_eq!(at(40.0), Outcome::HalfGap);
    assert_eq!(at(41.0), Outcome::Fail);
    assert_eq!(at(17.0), Outcome::Pass);
    // Without a baseline a missed row is a plain failure.
    assert_eq!(speed_outcome(40.0, 18.0, None, None), Outcome::Fail);
    // A row that met its bar at A0 had no gap to halve: getting worse is a failure.
    assert_eq!(half_gap_line(17.0, 17.8), None);
    assert_eq!(speed_outcome(17.5, 17.0, Some(17.0), Some(17.8)), Outcome::Fail);
    // Nothing measured, or nothing to compare with, never passes.
    assert_eq!(speed_outcome(f64::NAN, 18.0, Some(63.8), Some(17.8)), Outcome::Fail);
    assert_eq!(speed_outcome(10.0, f64::NAN, None, None), Outcome::Fail);
}

#[test]
fn memory_and_launch_never_half_gap() {
    let e = speed(500.0, 350.0, 16.7, 1, 17.0, 34.0);
    // Memory 0.6x and launch 1.2x, both much better than a terrible A0.
    let k = speed(600.0, 210.0, 16.0, 1, 17.0, 34.0);
    let a0 = (speed(5000.0, 3000.0, 63.0, 200, 60.0, 90.0), e.clone());
    let rows = evaluate_speed(&k, &e, Some(&a0), 0.05);
    assert_eq!(row(&rows, "memory (MB)").outcome, Outcome::Fail);
    assert_eq!(row(&rows, "launch to first screen (ms)").outcome, Outcome::Fail);
    assert_eq!(speed_verdict(&k, &e, Some(&a0), 0.05), Verdict::NoGo);
}

#[test]
fn speed_verdict_half_gap_only_when_every_missed_row_half_closed() {
    let e = speed(500.0, 350.0, 16.7, 1, 17.0, 34.0);
    let a0 = (speed(500.0, 170.0, 63.8, 201, 57.0, 90.0), e.clone());
    let v = |k: &Summary| speed_verdict(k, &e, Some(&a0), 0.05);
    assert_eq!(v(&speed(500.0, 170.0, 16.0, 5, 17.0, 42.5)), Verdict::Go);
    // Every missed row (frame median, long frames) past its half-gap line.
    let half = speed(500.0, 170.0, 40.0, 100, 17.0, 34.0);
    assert_eq!(v(&half), Verdict::HalfGap);
    assert_eq!(Verdict::HalfGap.to_string(), "HALF-GAP");
    // One missed row not half closed: the typing median is still 50 of 57.
    assert_eq!(v(&speed(500.0, 170.0, 40.0, 100, 50.0, 34.0)), Verdict::NoGo);
    // Without the baseline the same numbers are NO-GO.
    assert_eq!(speed_verdict(&half, &e, None, 0.05), Verdict::NoGo);
    assert_eq!(verdict(GateKind::Speed, &half, &e, 0.05), Verdict::NoGo);
    // Incomplete runs are a rerun, whatever the numbers.
    let short = Summary { completed: 5, ..half };
    assert_eq!(v(&short), Verdict::Incomplete);
    // A missing metric fails its row.
    let none = Summary { type_median_ms: None, ..speed(500.0, 170.0, 16.0, 1, 17.0, 34.0) };
    assert_eq!(v(&none), Verdict::NoGo);
}

#[test]
fn verdict_of_combines_row_outcomes_with_the_idle_one() {
    use Outcome::*;
    assert_eq!(verdict_of([Pass, Info, Pass]), Verdict::Go);
    assert_eq!(verdict_of([Pass, HalfGap]), Verdict::HalfGap);
    assert_eq!(verdict_of([HalfGap, Fail]), Verdict::NoGo);
}

#[test]
fn summary_json_round_trips() {
    let both = BenchSummary { karui: speed(512.5, 171.0, 33.4, 120, 41.0, 66.0), electron: speed(500.0, 350.0, 16.7, 1, 17.0, 34.1) };
    let text = serde_json::to_string(&both).unwrap();
    let json: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(json["karui"]["frame_median_ms"], 33.4);
    assert_eq!(json["electron"]["type_p95_ms"], 34.1);
    let back: BenchSummary = serde_json::from_str(&text).unwrap();
    assert_eq!(back, both);
}

#[test]
fn speed_report_is_gating_and_shows_the_outcomes() {
    let e = speed(500.0, 350.0, 16.7, 1, 17.0, 34.0);
    let a0 = (speed(500.0, 170.0, 63.8, 201, 57.0, 90.0), speed(500.0, 350.0, 17.8, 1, 17.0, 34.0));
    let k = speed(500.0, 170.0, 40.0, 1, 17.0, 34.0);
    let warm = cs(Condition::Warm, k.clone(), Some(e.clone()));
    let cold = cs(Condition::Cold, k, Some(e));
    let md = render_gate_report(GateKind::Speed, "hdr", Some(&warm), Some(&cold), Some(&a0), 0.05);
    assert!(md.contains("| scroll frame median (ms) | 40.0 | 16.7 | HALF-GAP (bar 16.7, half-gap line 40.8) |"), "{md}");
    assert!(md.contains("| typing median (ms) | 17.0 | 17.0 | PASS (bar 17.0, half-gap line "), "{md}");
    assert!(md.contains("**Verdict (warm, gating): HALF-GAP**"), "{md}");
    // The A0 baseline is warm, so the cold section has no half-gap.
    assert!(md.contains("Cold verdict (reported, not gating): NO-GO"), "{md}");
    assert!(md.contains("## Interactive rows (gating)"), "{md}");
    assert!(!md.contains("reported, not gating, in M2"), "{md}");
    // The spike report is as it was.
    let spike_md = render_report("hdr", Some(&warm), None, 0.05);
    assert!(spike_md.contains("## Interactive rows (reported, not gating)"), "{spike_md}");
}

fn profile(phase: &str, walk: f64, nodes: u32) -> FrameProfile {
    FrameProfile { phase: Some(phase.into()), walk, nodes_built: nodes, present: 2.0, ..Default::default() }
}

#[test]
fn frame_profile_is_read_from_the_interactive_report_and_merged() {
    let mut first: ProbeReport = serde_json::from_str(r#"{"engine":"karui","gridSinceLaunch":500}"#).unwrap();
    let second: ProbeReport = serde_json::from_str(
        r#"{"engine":"karui","phase":"interactive","driveStart":2000,"frameMs":[16.6],"typeMs":[30.0],
            "frameProfile":[{"walk":1.5,"style":2,"build":3,"layout":4,"paint":5,"present":6,"nodesBuilt":7,"stylesComputed":8,"wholeTreePasses":5,"elements":900,"phase":"scroll"}]}"#,
    )
    .unwrap();
    first.merge_interactive(second.clone(), 1500);
    let p = &first.frame_profile[0];
    assert_eq!((p.walk, p.present, p.nodes_built, p.styles_computed, p.whole_tree_passes, p.elements), (1.5, 6.0, 7, 8, 5, 900));
    assert_eq!(p.phase.as_deref(), Some("scroll"));
    // Samples that are dropped take their profile with them.
    let mut early = first.clone();
    early.merge_interactive(second, 2500);
    assert!(early.frame_profile.is_empty());
    // A re-take's profile moves with its samples.
    let mut retake = run(Some(rep(vec![16.0], vec![20.0])), false);
    retake.report.as_mut().unwrap().frame_profile = vec![profile("scroll", 9.0, 1)];
    let mut queue = vec![retake, no_interactive()];
    let attempts = run_with_retries(|| queue.pop().unwrap());
    assert_eq!(attempts[0].report.as_ref().unwrap().frame_profile.len(), 1);
}

#[test]
fn frame_profile_table_splits_scroll_and_typing_frames() {
    let mut a = run(Some(rep(vec![], vec![])), false);
    a.condition = Condition::Warm;
    a.report.as_mut().unwrap().frame_profile =
        vec![profile("scroll", 1.0, 100), profile("scroll", 3.0, 300), profile("typing", 8.0, 50)];
    let md = profile_table(&[a.clone()]);
    assert!(md.contains("## Frame profile (KarUI, medians per frame)"), "{md}");
    assert!(md.contains("| Part | Scroll frames | Typing frames |"), "{md}");
    assert!(md.contains("| frames | 2 | 1 |"), "{md}");
    assert!(md.contains("| walk (ms) | 2.00 | 8.00 |"), "{md}");
    assert!(md.contains("| present (ms) | 2.00 | 2.00 |"), "{md}");
    assert!(md.contains("| nodes built | 200 | 50 |"), "{md}");
    // Re-takes and Electron runs are not pooled; with nothing to pool there is no table.
    let mut retake = a.clone();
    retake.counts = false;
    let mut electron = a;
    electron.engine = Engine::Electron;
    assert_eq!(profile_table(&[retake, electron]), "");
}

#[test]
fn typing_trace_table_splits_the_first_key_from_the_rest() {
    let key = |sent: f64, deq: Option<f64>, applied: f64, drawn: f64, presented: f64| TypingTrace {
        key_at: 0.0,
        event_sent: Some(sent),
        event_dequeued: deq,
        batch_sent: deq.map(|d| d + 2.0),
        batch_received: Some(deq.map_or(applied, |d| d + 2.5)),
        batch_applied: Some(applied),
        drawn,
        presented,
    };
    let mut a = run(Some(rep(vec![], vec![])), false);
    a.condition = Condition::Warm;
    a.report.as_mut().unwrap().typing_trace = vec![
        key(0.2, Some(20.0), 23.0, 30.0, 46.0),
        key(0.1, Some(0.6), 3.5, 10.0, 26.0),
        key(0.1, Some(0.4), 3.3, 16.0, 32.0),
    ];
    let md = typing_trace_table(&[a.clone()]);
    assert!(md.contains("## Typing trace (KarUI, medians)"), "{md}");
    assert!(md.contains("| Stage | First key (1) | Later keys (2) |"), "{md}");
    assert!(md.contains("| queued until the page's dispatcher runs it | 19.8 | 0.4 |"), "{md}");
    assert!(md.contains("| page: handlers, React, commit | 2.0 | 2.0 |"), "{md}");
    assert!(md.contains("| wait for the drawing frame | 7.0 | 9.6 |"), "{md}");
    assert!(md.contains("| sample | 46.0 | 29.0 |"), "{md}");
    // Without the renderer's stamps its stages are missing, not made up.
    a.report.as_mut().unwrap().typing_trace = vec![key(0.2, None, 23.0, 30.0, 46.0)];
    assert!(typing_trace_table(&[a.clone()]).contains("| batch transfer to the UI thread | missing | missing |"));
    // Nor are the host's, when its probe never saw the answer.
    let mut unseen = key(0.2, Some(20.0), 23.0, 30.0, 46.0);
    (unseen.batch_received, unseen.batch_applied) = (None, None);
    a.report.as_mut().unwrap().typing_trace = vec![unseen];
    let md = typing_trace_table(&[a.clone()]);
    assert!(md.contains("| wait for the drawing frame | missing | missing |"), "{md}");
    assert!(md.contains("| key to answer applied | missing | missing |"), "{md}");
    assert!(md.contains("| sample | 46.0 | missing |"), "{md}");
    let mut electron = a;
    electron.engine = Engine::Electron;
    assert_eq!(typing_trace_table(&[electron]), "");
}

#[test]
fn speed_gate_is_incomplete_on_partial_samples() {
    let spec = DriveSpec::default();
    let full = || {
        let mut r = run(Some(rep(vec![16.0; spec.scroll_steps as usize], vec![10.0; spec.type_text.len()])), false);
        r.condition = Condition::Warm;
        r
    };
    let six = |odd: RunResult| {
        let mut runs = vec![full(); 5];
        runs.push(odd);
        summarize(&runs)
    };
    let whole = six(full());
    assert_eq!(whole.partial_runs, 0);
    let mut failed = full();
    failed.report.as_mut().unwrap().interactive_fail = Some("typing: keystroke 3 not drawn".into());
    let mut short_scroll = full();
    short_scroll.report.as_mut().unwrap().frame_ms.pop();
    let mut short_typing = full();
    short_typing.report.as_mut().unwrap().type_ms.pop();
    assert_eq!(speed_verdict(&whole, &whole, None, 0.05), Verdict::NoGo, "memory is 1.0x Electron");
    // Numbers that would be GO, and numbers that would be HALF-GAP.
    let e = Summary { mem_mb: Some(350.0), ..whole.clone() };
    let go = Summary { mem_mb: Some(100.0), ..whole.clone() };
    let half = Summary { frame_median_ms: Some(30.0), ..go.clone() };
    let a0 = (Summary { frame_median_ms: Some(60.0), ..go.clone() }, e.clone());
    assert_eq!(speed_verdict(&go, &e, Some(&a0), 0.05), Verdict::Go);
    assert_eq!(speed_verdict(&half, &e, Some(&a0), 0.05), Verdict::HalfGap);
    for odd in [failed, short_scroll, short_typing] {
        let partial = six(odd).partial_runs;
        assert_eq!(partial, 1);
        for k in [&go, &half] {
            let k = Summary { partial_runs: partial, ..k.clone() };
            assert_eq!(speed_verdict(&k, &e, Some(&a0), 0.05), Verdict::Incomplete, "KarUI partial");
        }
        let e_partial = Summary { partial_runs: partial, ..e.clone() };
        assert_eq!(speed_verdict(&go, &e_partial, Some(&a0), 0.05), Verdict::Incomplete, "Electron partial");
        // A half-gap rests on the baseline, so a partial baseline cannot give one.
        let bad_a0 = (Summary { partial_runs: partial, ..a0.0.clone() }, a0.1.clone());
        assert_eq!(speed_verdict(&half, &e, Some(&bad_a0), 0.05), Verdict::Incomplete, "baseline partial");
    }
    // The report says why, and the spike gate is unaffected.
    let k = Summary { partial_runs: 1, ..go };
    let warm = cs(Condition::Warm, k.clone(), Some(e.clone()));
    let md = render_gate_report(GateKind::Speed, "hdr", Some(&warm), None, None, 0.05);
    assert!(md.contains("Partial interactive samples: KarUI 1 run(s), Electron 0, baseline 0"), "{md}");
    assert!(md.contains("**Verdict (warm, gating): INCOMPLETE (rerun)**"), "{md}");
    assert_eq!(verdict(GateKind::Spike, &k, &e, 0.05), Verdict::Go);
}

#[test]
fn summary_json_missing_a_field_still_loads() {
    // A committed baseline from before a field was added.
    let text = r#"{"karui":{"runs":6,"completed":6,"frame_median_ms":33.4},"electron":{"runs":6,"completed":6}}"#;
    let both: BenchSummary = serde_json::from_str(text).unwrap();
    assert_eq!((both.karui.runs, both.karui.frame_median_ms), (6, Some(33.4)));
    assert_eq!((both.karui.long_frames, both.karui.errors, both.karui.partial_runs), (0, 0, 0));
    assert_eq!(both.electron.type_p95_ms, None);
    // Both engines are still required: anything else is not a summary.json.
    assert!(serde_json::from_str::<BenchSummary>("{}").is_err());
}

/// The note says how both engines' typing endpoints stay two frames of a running clock: each keeps
/// its frames running, so no idle catch-up frame ends a sample early.
#[test]
fn interactive_note_says_both_engines_keep_frames_running_while_typing() {
    let note = gate::INTERACTIVE_NOTE;
    let typing = note.lines().find(|l| l.starts_with("- Typing")).expect("a typing line");
    for want in ["catch-up frame", "requestAnimationFrame` loop", "Event Timing", "Both engines keep their frames running", "next-frame callback that asks for the next one"] {
        assert!(typing.contains(want), "{want} in {typing}");
    }
}
