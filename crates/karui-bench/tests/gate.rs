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
        fail: None,
    }
}

fn run(report: Option<ProbeReport>, timed_out: bool) -> RunResult {
    RunResult { engine: Engine::Karui, report, mem_mb: Some(100.0), timed_out, fixture_used: true }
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
fn spike_shows_na_for_scroll() {
    let (k, e) = (spike(500.0, 170.0, 3, 6), spike(500.0, 350.0, 0, 6));
    let rows = evaluate(GateKind::Spike, &k, &e, 0.05);
    let md = render_markdown(&rows, "hdr", Verdict::Go);
    assert!(md.contains("| scroll frame median (ms) | n/a | n/a | \u{2014} |\n"), "{md}");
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
