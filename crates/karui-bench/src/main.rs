use anyhow::{anyhow, bail, Context, Result};
use karui_bench::gate::{profile_table, render_gate_report, typing_trace_table, BenchSummary, Summary};
use karui_bench::isolation::{absolutize, check_env, RealCacheWatch};
use karui_bench::prepare::{prepare_electron_stage, prepare_karui_stage, write_probe, ProbeConfig};
use karui_bench::proc_tree::{spawn, MemReading, MEM_KIND};
use karui_bench::report_server::ReportServer;
use karui_bench::warm::{env_with_dirs, run_env, WarmStore};
use karui_bench::{retries_line, retry_count, run_with_retries, summarize, ExitInfo, NO_INTERACTIVE_REPORT, Condition, ConditionSummary, DriveSpec, Engine, GateKind, ProbeReport, RunResult};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const PROBE_JS: &str = include_str!("../../../bench/probe.js");

/// The window is open and the first screen is up; memory is read this long after the report, the
/// same for both engines.
const SETTLE: Duration = Duration::from_secs(3);
/// A run that has not reported by now did not complete.
const REPORT_TIMEOUT: Duration = Duration::from_secs(45);
/// The interactive report (scroll and typing) is waited for this long after memory was read. The
/// drive starts `DriveSpec::start_after_ms` after the first screen and takes about 3 s.
const INTERACTIVE_TIMEOUT: Duration = Duration::from_secs(30);

const USAGE: &str = "usage: karui-bench --karui <bin> --karui-app <dir> --electron <bin> --electron-app <dir> --profile <dir> [--runs 6] [--tolerance 0.05] [--gate spike|speed] [--baseline <summary.json>] [--condition cold|warm|both] [--only karui|electron] [--visible] [--out <dir>]\n       karui-bench --idle-cpu --karui <bin> --karui-app <dir> --profile <dir> [--runs 3] [--settle-s 15] [--window-s 20] [--baseline-pct <pct>]\n       karui-bench --measure-only [--visible] [--warm-root <dir>] -- <cmd> [args...]";

struct Args {
    karui: PathBuf,
    karui_app: PathBuf,
    electron: PathBuf,
    electron_app: PathBuf,
    profile: PathBuf,
    runs: usize,
    tolerance: f64,
    out: PathBuf,
    cold: bool,
    warm: bool,
    only: Option<Engine>,
    visible: bool,
    gate: GateKind,
    /// The speed gate's A0 `summary.json`.
    baseline: Option<PathBuf>,
}

fn parse_args(args: Vec<String>) -> Result<Args> {
    let mut it = args.into_iter();
    let (mut karui, mut karui_app, mut electron, mut electron_app, mut profile, mut out) =
        (None, None, None, None, None, None);
    let (mut runs, mut tolerance) = (6usize, 0.05f64);
    let (mut cold, mut warm, mut only, mut visible) = (true, true, None, false);
    let (mut gate, mut baseline) = (GateKind::Spike, None);
    while let Some(a) = it.next() {
        let mut val = || it.next().ok_or_else(|| anyhow!("{a} needs a value"));
        match a.as_str() {
            "--karui" => karui = Some(PathBuf::from(val()?)),
            "--karui-app" => karui_app = Some(PathBuf::from(val()?)),
            "--electron" => electron = Some(PathBuf::from(val()?)),
            "--electron-app" => electron_app = Some(PathBuf::from(val()?)),
            "--profile" => profile = Some(PathBuf::from(val()?)),
            "--runs" => runs = val()?.parse()?,
            "--tolerance" => tolerance = val()?.parse()?,
            "--gate" => {
                gate = match val()?.as_str() {
                    "spike" => GateKind::Spike,
                    "speed" => GateKind::Speed,
                    other => bail!("--gate {other}: the whole app runs the spike or the speed gate"),
                };
            }
            "--baseline" => baseline = Some(absolutize(Path::new(&val()?))?),
            "--condition" => {
                let c = val()?;
                (cold, warm) = match c.as_str() {
                    "cold" => (true, false),
                    "warm" => (false, true),
                    "both" => (true, true),
                    other => bail!("--condition {other}: expected cold, warm or both"),
                };
            }
            "--visible" => visible = true,
            "--only" => {
                only = Some(match val()?.as_str() {
                    "karui" => Engine::Karui,
                    "electron" => Engine::Electron,
                    other => bail!("--only {other}: expected karui or electron"),
                });
            }
            "--out" => out = Some(PathBuf::from(val()?)),
            other => bail!("unknown argument {other}"),
        }
    }
    // Every path is made absolute here: a relative one would leak into the isolation env vars,
    // and apps ignore a relative XDG_CACHE_HOME and use the owner's real ~/.cache.
    let need = |v: Option<PathBuf>, name: &str| -> Result<PathBuf> {
        absolutize(&v.ok_or_else(|| anyhow!("{name} is required"))?)
    };
    let out = out.unwrap_or_else(|| PathBuf::from(format!("results/{}-{}", today(), std::env::consts::OS)));
    if baseline.is_some() && gate != GateKind::Speed {
        bail!("--baseline needs --gate speed");
    }
    Ok(Args {
        gate,
        baseline,
        karui: need(karui, "--karui")?,
        karui_app: need(karui_app, "--karui-app")?,
        electron: need(electron, "--electron")?,
        electron_app: need(electron_app, "--electron-app")?,
        profile: need(profile, "--profile")?,
        runs,
        tolerance,
        cold,
        warm,
        only,
        visible,
        out: absolutize(&out)?,
    })
}

#[cfg(any(target_os = "linux", test))]
struct IdleArgs {
    karui: PathBuf,
    karui_app: PathBuf,
    profile: PathBuf,
    runs: usize,
    /// From launch to the start of the CPU window.
    settle_s: u64,
    window_s: u64,
    /// A0's median, for the half-gap rule.
    baseline_pct: Option<f64>,
}

/// The arguments after `--idle-cpu`.
#[cfg(any(target_os = "linux", test))]
fn parse_idle_args(args: Vec<String>) -> Result<IdleArgs> {
    let mut it = args.into_iter();
    let (mut karui, mut karui_app, mut profile, mut baseline_pct) = (None, None, None, None);
    let (mut runs, mut settle_s, mut window_s) = (3usize, 15u64, 20u64);
    while let Some(a) = it.next() {
        let mut val = || it.next().ok_or_else(|| anyhow!("{a} needs a value"));
        match a.as_str() {
            "--karui" => karui = Some(absolutize(Path::new(&val()?))?),
            "--karui-app" => karui_app = Some(absolutize(Path::new(&val()?))?),
            "--profile" => profile = Some(absolutize(Path::new(&val()?))?),
            "--runs" => runs = val()?.parse()?,
            "--settle-s" => settle_s = val()?.parse()?,
            "--window-s" => window_s = val()?.parse()?,
            "--baseline-pct" => baseline_pct = Some(val()?.parse()?),
            other => bail!("unknown argument {other} for --idle-cpu"),
        }
    }
    if runs == 0 || window_s == 0 {
        bail!("--runs and --window-s must be at least 1");
    }
    let need = |v: Option<PathBuf>, name: &str| v.ok_or_else(|| anyhow!("{name} is required"));
    Ok(IdleArgs {
        karui: need(karui, "--karui")?,
        karui_app: need(karui_app, "--karui-app")?,
        profile: need(profile, "--profile")?,
        runs,
        settle_s,
        window_s,
        baseline_pct,
    })
}

/// The idle bar is for a page with something animating: without the dot an idle app reads 0% and
/// would pass. `stage-hml.mjs --pulse-dot` marks its stage in `stage.json`.
#[cfg(any(target_os = "linux", test))]
fn check_pulse_stage(karui_app: &Path) -> Result<()> {
    let path = karui_app.join("stage.json");
    let text = std::fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
    let stage: serde_json::Value = serde_json::from_str(&text).with_context(|| format!("parsing {}", path.display()))?;
    if stage["pulseDot"] != true {
        bail!("{} has no pulse dot: stage it with `node scripts/stage-hml.mjs … --pulse-dot --out target/stage-pulse`", karui_app.display());
    }
    Ok(())
}

/// One idle launch: the CPU KarUI's process tree uses over the window, as percent of one core.
/// Anything that could make an app that is not idling on its first screen read as 0% fails the run.
#[cfg(target_os = "linux")]
fn idle_run(args: &IdleArgs, session: &Session) -> Result<f64> {
    let root = tempfile::tempdir()?;
    let env = run_env(root.path(), Condition::Cold, None);
    let app_data = root.path().join("appdata");
    for (_, dir) in &env {
        std::fs::create_dir_all(dir)?;
    }
    let stage = root.path().join("stage");
    let expected_fetched_at = prepare_profile(&args.profile, &app_data, now_ms())?;
    prepare_karui_stage(&args.karui_app, &stage)?;
    let server = ReportServer::start()?;
    let mut cmd = Command::new(&args.karui);
    cmd.arg("--app-dir").arg(&stage).arg("--bench-report").arg(server.url()).arg("--bench-t0").arg(now_ms().to_string());
    cmd.envs(env.iter().map(|(k, v)| (*k, v)));
    session.apply(&mut cmd);
    guard_launch(&cmd)?;
    cmd.stdin(Stdio::null()).stdout(Stdio::null());
    let launched = std::time::Instant::now();
    let mut proc = spawn(cmd).context("spawning karui")?;
    let body = server.wait_report(REPORT_TIMEOUT).ok_or_else(|| anyhow!("no first-screen report within {REPORT_TIMEOUT:?}"))?;
    let report: ProbeReport = serde_json::from_str(&body)?;
    if report.errors > 0 {
        bail!("the page had {} JS errors", report.errors);
    }
    std::thread::sleep(Duration::from_secs(args.settle_s).saturating_sub(launched.elapsed()));
    session.check_tree(&proc)?;
    let before = proc.tree_cpu_ticks();
    let start = std::time::Instant::now();
    std::thread::sleep(Duration::from_secs(args.window_s));
    let after = proc.tree_cpu_ticks();
    let seconds = start.elapsed().as_secs_f64();
    if let Some(status) = proc.try_exit() {
        bail!("karui {} before the window ended", exit_info(&status));
    }
    proc.kill_tree();
    if fetched_at(&app_data)? != expected_fetched_at {
        bail!("ecosystem.json fetchedAt changed: the app did not idle on the fixture");
    }
    // SAFETY: sysconf has no preconditions.
    let ticks_per_s = unsafe { libc::sysconf(libc::_SC_CLK_TCK) } as f64;
    Ok(karui_bench::proc_tree::cpu_percent(&before, &after, ticks_per_s, seconds))
}

/// `--idle-cpu`: KarUI's CPU while it sits on the first screen of `--karui-app` (a `--pulse-dot`
/// stage), headless.
#[cfg(target_os = "linux")]
fn idle_cpu(argv: &[String]) -> Result<()> {
    use karui_bench::gate::{speed_outcome, IDLE_CPU_BAR_PCT};
    let args = parse_idle_args(argv.to_vec()).unwrap_or_else(|e| {
        eprintln!("{USAGE}\n{e}");
        std::process::exit(2);
    });
    check_pulse_stage(&args.karui_app)?;
    let watch = RealCacheWatch::start();
    let mut session = Session::start(false)?;
    let result = (|| -> Result<Vec<f64>> {
        let mut percents = Vec::new();
        for i in 0..args.runs {
            let pct = idle_run(&args, &session).with_context(|| format!("idle run {}", i + 1))?;
            println!("run {}: {pct:.1}% of one core over {} s", i + 1, args.window_s);
            percents.push(pct);
        }
        Ok(percents)
    })();
    session.shutdown();
    let touched = watch.as_ref().map_or(Ok(()), RealCacheWatch::verify);
    let median = karui_bench::stats::median(&result?).ok_or_else(|| anyhow!("no idle runs"))?;
    let outcome = speed_outcome(median, IDLE_CPU_BAR_PCT, args.baseline_pct, Some(IDLE_CPU_BAR_PCT));
    println!("median: {median:.1}% of one core (bar {IDLE_CPU_BAR_PCT:.1}%)");
    println!("idle CPU: {}", outcome.word());
    touched
}

#[cfg(not(target_os = "linux"))]
fn idle_cpu(_: &[String]) -> Result<()> {
    bail!("--idle-cpu is measured on Linux only")
}

/// The `--baseline` file's (KarUI, Electron) summaries.
fn read_baseline(path: &Path) -> Result<(Summary, Summary)> {
    let text = std::fs::read_to_string(path).with_context(|| format!("reading the baseline {}", path.display()))?;
    let summary: BenchSummary = serde_json::from_str(&text).with_context(|| format!("{} is not a summary.json", path.display()))?;
    Ok((summary.karui, summary.electron))
}

fn today() -> String {
    let days = (SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs() / 86400) as i64;
    let (y, m, d) = civil_from_days(days);
    format!("{y:04}-{m:02}-{d:02}")
}

/// Days since 1970-01-01 -> (year, month, day), after Howard Hinnant's civil-from-days.
fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z.rem_euclid(146097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y, m, d)
}

fn dir_size(p: &Path) -> u64 {
    let Ok(md) = std::fs::symlink_metadata(p) else { return 0 };
    if md.is_dir() {
        std::fs::read_dir(p).map_or(0, |rd| rd.flatten().map(|e| dir_size(&e.path())).sum())
    } else {
        md.len()
    }
}

fn mb(bytes: u64) -> f64 {
    bytes as f64 / (1024.0 * 1024.0)
}

fn now_ms() -> u128 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis()
}

/// `node bench/prepare-profile.mjs <fixture> <appData> --now <iso>` seeds a fresh profile for one
/// run. Returns the `fetchedAt` it wrote, which the app must leave alone.
fn prepare_profile(fixture: &Path, app_data: &Path, now_ms: u128) -> Result<String> {
    let now = iso_utc(now_ms);
    let status = Command::new("node")
        .arg("bench/prepare-profile.mjs")
        .arg(fixture)
        .arg(app_data)
        .args(["--now", &now])
        .status()
        .context("running node bench/prepare-profile.mjs (run the bench from the repo root)")?;
    if !status.success() {
        bail!("prepare-profile failed ({status})");
    }
    fetched_at(app_data).context("reading the prepared fetchedAt")
}

fn fetched_at(app_data: &Path) -> Result<String> {
    let path = app_data.join("hml").join("cache").join("ecosystem.json");
    let json: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path)?)?;
    json["fetchedAt"].as_str().map(str::to_owned).ok_or_else(|| anyhow!("{} has no fetchedAt", path.display()))
}

/// `2026-12-20T21:24:17.326Z`, the format `Date.prototype.toISOString` gives.
fn iso_utc(ms: u128) -> String {
    let secs = (ms / 1000) as i64;
    let (days, rem) = (secs.div_euclid(86400), secs.rem_euclid(86400));
    let (y, m, d) = civil_from_days(days);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.{:03}Z", rem / 3600, rem % 3600 / 60, rem % 60, ms % 1000)
}

/// One launch. `warm` is the store when this is a warm run (the engine's own GPU, shader and code
/// caches persist there); a cold run gets everything fresh under its own temp dir.
fn run_once(args: &Args, engine: Engine, warm: Option<&WarmStore>, session: &Session) -> Result<RunResult> {
    let condition = if warm.is_some() { Condition::Warm } else { Condition::Cold };
    // Everything the app can write lives under `root`, fresh for this run and gone after it,
    // except what a warm run keeps in the store.
    let root = tempfile::tempdir()?;
    let env = run_env(root.path(), condition, warm.map(|w| (w, engine)));
    let app_data = root.path().join("appdata");
    for (_, dir) in &env {
        std::fs::create_dir_all(dir)?;
    }
    // A warm run's stage sits at the same path every time, as for an installed app, so anything a
    // cache keys by path can hit. A cold run's stage is a per-run temp path.
    let stage = match warm {
        Some(w) => {
            let stage = w.stage(engine);
            if stage.exists() {
                std::fs::remove_dir_all(&stage)?;
            }
            stage
        }
        None => root.path().join("stage"),
    };
    let expected_fetched_at = prepare_profile(&args.profile, &app_data, now_ms())?;
    if let Some(w) = warm {
        w.restore_into(engine, &app_data.join("hml"))?;
    }
    let server = ReportServer::start()?;
    let drive = DriveSpec::default();
    let drive_file = root.path().join("bench-drive.json");
    std::fs::write(&drive_file, serde_json::to_string(&drive)?)?;
    let (name, mut cmd) = match engine {
        Engine::Karui => {
            prepare_karui_stage(&args.karui_app, &stage)?;
            ("karui", Command::new(&args.karui))
        }
        Engine::Electron => {
            let config = ProbeConfig { t0_ms: 0, report_url: &server.url(), drive: Some(&drive) };
            // t0 is not known yet: the probe file is rewritten with it just before launch, so the
            // clock starts after all the setup, as it does for KarUI.
            prepare_electron_stage(&args.electron_app, &stage, PROBE_JS, &config)?;
            ("electron", Command::new(&args.electron))
        }
    };
    let t0 = now_ms();
    match engine {
        Engine::Karui => {
            cmd.arg("--app-dir").arg(&stage).arg("--bench-report").arg(server.url()).arg("--bench-t0").arg(t0.to_string());
            cmd.arg("--bench-drive").arg(&drive_file);
        }
        Engine::Electron => {
            write_probe(&stage, PROBE_JS, &ProbeConfig { t0_ms: t0, report_url: &server.url(), drive: Some(&drive) })?;
            // Electron 44 hangs before 'ready' on native Wayland on the dev machine; XWayland works.
            // The ozone platform has to be chosen on the command line, before main.js runs.
            #[cfg(target_os = "linux")]
            cmd.arg("--ozone-platform=x11");
            // Windows: Electron ignores %APPDATA% for userData, so say where it is.
            #[cfg(windows)]
            cmd.arg(format!("--user-data-dir={}", app_data.join("hml").display()));
            cmd.arg(&stage);
        }
    }
    // Both engines get the same kind of profile, cache and config locations; the owner's real HML
    // profile and caches are never touched.
    cmd.envs(env.iter().map(|(k, v)| (*k, v)));
    session.apply(&mut cmd);
    guard_launch(&cmd)?;
    cmd.stdin(Stdio::null()).stdout(Stdio::null());
    let mut proc = spawn(cmd).with_context(|| format!("spawning {name}"))?;
    let body = server.wait_report(REPORT_TIMEOUT);
    let mut result = RunResult { timed_out: body.is_none(), ..RunResult::new(engine, condition) };
    if let Some(body) = &body {
        std::thread::sleep(SETTLE);
        result.mem_mb = Some(proc.tree_memory_mb().mb);
        let memory_read_at = now_ms();
        session.check_tree(&proc)?;
        match serde_json::from_str::<ProbeReport>(body) {
            Ok(r) => result.report = Some(r),
            Err(e) => eprintln!("{name}: unparseable report ({e}): {body}"),
        }
        // Then the scripted scroll and typing (reported, not gating): a missing or unparseable
        // second report leaves the run complete for launch and memory, with no samples.
        if let Some(report) = result.report.as_mut() {
            let second = server.wait_report(INTERACTIVE_TIMEOUT);
            match second.as_deref().map(serde_json::from_str::<ProbeReport>) {
                Some(Ok(second)) => report.merge_interactive(second, memory_read_at),
                Some(Err(e)) => report.interactive_fail = Some(format!("{NO_INTERACTIVE_REPORT} (unparseable: {e})")),
                None => report.interactive_fail = Some(format!("{NO_INTERACTIVE_REPORT} within {INTERACTIVE_TIMEOUT:?}")),
            }
            if let Some(why) = &report.interactive_fail {
                eprintln!("{name}: interactive: {why}");
            }
        }
    } else {
        eprintln!("{name}: no report within {REPORT_TIMEOUT:?}");
    }
    // Did the engine end on its own before the bench was done with it? A non-zero code or a
    // signal is a crash: the run fails (and is never retried).
    result.exited = proc.try_exit().map(|status| exit_info(&status));
    if let Some(exit) = &result.exited {
        eprintln!("{name}: the engine {exit} before the bench was done");
    }
    proc.kill_tree();
    std::thread::sleep(Duration::from_secs(2));
    // The app must have used the prepared profile: a different `fetchedAt` means it refreshed (or
    // replaced) the ecosystem cache, so what ran was not the fixture.
    match fetched_at(&app_data) {
        Ok(now) if now == expected_fetched_at => {}
        other => {
            eprintln!("{name}: ecosystem.json fetchedAt changed ({other:?}); the run does not count");
            result.fixture_used = false;
        }
    }
    if let Some(w) = warm {
        if !result.timed_out {
            w.save_from(engine, &app_data.join("hml"))?;
        }
    }
    Ok(result)
}

fn conditions(args: &Args) -> &'static str {
    match (args.cold, args.warm) {
        (true, true) => "cold and warm",
        (true, false) => "cold only",
        _ => "warm only",
    }
}

fn header(args: &Args) -> String {
    let mut sys = sysinfo::System::new_all();
    sys.refresh_all();
    let cpu = sys.cpus().first().map_or("unknown".to_string(), |c| c.brand().trim().to_string());
    let karui_size = std::fs::metadata(&args.karui).map_or(0, |m| m.len());
    let electron_size = args.electron.parent().map_or(0, dir_size);
    let (title, baseline) = match args.gate {
        GateKind::Speed => (
            "M3 speed gate",
            // The file name only: a full path names the machine's user.
            format!(
                "\n- Baseline: {}",
                args.baseline.as_deref().and_then(Path::file_name).map_or("none (no half-gap rule)".into(), |n| n.to_string_lossy().into_owned())
            ),
        ),
        _ => ("spike gate", String::new()),
    };
    format!(
        "# KarUI vs Electron {title} (whole app, HML grid screen)\n\n- OS: {} {}\n- CPU: {} ({} threads)\n- RAM: {:.1} GB\n- Runs per engine: {}\n- Conditions: {}\n- Warm definition: the installed app's second launch (whole cache dir and whole userData persist after one discarded warm-up; HML's data files re-seeded)\n- Display: {}\n- Tolerance: {}\n- Memory kind: {}\n- {}\n- KarUI binary size: {:.1} MB\n- Electron install size: {:.1} MB{baseline}",
        sysinfo::System::name().unwrap_or_default(),
        sysinfo::System::os_version().unwrap_or_default(),
        cpu,
        sys.cpus().len(),
        sys.total_memory() as f64 / (1024.0 * 1024.0 * 1024.0),
        args.runs,
        conditions(args),
        if args.visible { "visible desktop" } else { "headless cage session" },
        args.tolerance,
        MEM_KIND,
        karui_bench::gate::LONG_FRAME_DEFINITION,
        mb(karui_size),
        mb(electron_size),
    )
}

/// A per-attempt table of the raw numbers, so the spread behind each median is visible. Every
/// attempt is listed, re-takes included, with what happened to it.
fn raw_table(all: &[RunResult]) -> String {
    let mut s = String::from("\n## Runs\n\n| Engine | Condition | Completed | Launch (ms) | Memory (MB) | JS errors | Scroll frames / keystrokes | Window active | Notes |\n|---|---|---|---|---|---|---|---|---|\n");
    for r in all {
        let done = if !r.counts { "re-take (not gating)" } else if r.completed() { "yes" } else { "no" };
        let launch = r.report.as_ref().map_or("-".into(), |p| format!("{:.0}", p.grid_since_launch));
        let mem = r.mem_mb.map_or("-".into(), |m| format!("{m:.1}"));
        let errors = r.report.as_ref().map_or("-".into(), |p| p.errors.to_string());
        let samples = r.report.as_ref().map_or("-".into(), |p| format!("{} / {}", p.frame_ms.len(), p.type_ms.len()));
        let active = r.report.as_ref().and_then(|p| p.window_active).map_or("-", |a| if a { "yes" } else { "no" });
        let mut notes: Vec<String> = Vec::new();
        if let Some(e) = &r.error {
            notes.push(format!("error: {e}"));
        }
        if r.timed_out && r.error.is_none() {
            notes.push(format!("no first-screen report within {REPORT_TIMEOUT:?}"));
        }
        if let Some(exit) = &r.exited {
            notes.push(format!("{}engine {exit} before the bench was done", if r.crashed() { "crash: " } else { "" }));
        }
        if !r.fixture_used {
            notes.push("did not use the fixture profile".into());
        }
        if let Some(why) = r.report.as_ref().and_then(|p| p.interactive_fail.as_deref()) {
            notes.push(format!("interactive: {why}"));
        }
        if let Some(note) = &r.note {
            notes.push(note.clone());
        }
        let notes = notes.join("; ").replace('|', "/");
        s.push_str(&format!(
            "| {:?} | {} | {done} | {launch} | {mem} | {errors} | {samples} | {active} | {notes} |\n",
            r.engine,
            r.condition.name(),
        ));
    }
    s
}

/// Isolation variables the bench sets on a launch.
const ISOLATION_VARS: &[&str] = &[
    "HOME",
    "XDG_CONFIG_HOME",
    "XDG_CACHE_HOME",
    "XDG_DATA_HOME",
    "XDG_STATE_HOME",
    "APPDATA",
    "LOCALAPPDATA",
    "XDG_RUNTIME_DIR",
];

/// Before every launch: each isolation variable set on `cmd` is absolute and outside the owner's
/// real config, cache and data dirs. Fails the run otherwise.
fn guard_launch(cmd: &Command) -> Result<()> {
    let set: Vec<(&str, PathBuf)> = cmd
        .get_envs()
        .filter_map(|(k, v)| Some((k.to_str()?, PathBuf::from(v?))))
        .filter(|(k, _)| ISOLATION_VARS.contains(k))
        .collect();
    check_env(set.iter().map(|(k, v)| (*k, v.as_path())))?;
    let linux: &[&str] = if cfg!(target_os = "linux") { &["HOME", "XDG_DATA_HOME", "XDG_STATE_HOME"] } else { &[] };
    for required in ["XDG_CONFIG_HOME", "XDG_CACHE_HOME", "APPDATA", "LOCALAPPDATA"].iter().chain(linux) {
        if !set.iter().any(|(k, _)| k == required) {
            bail!("isolation: {required} is not set for the launch");
        }
    }
    Ok(())
}

/// Where the apps open: a headless cage session, or the real desktop with `--visible`.
struct Session {
    #[cfg(target_os = "linux")]
    headless: Option<karui_bench::headless::Headless>,
}

impl Session {
    fn start(visible: bool) -> Result<Session> {
        #[cfg(target_os = "linux")]
        {
            if visible {
                return Ok(Session { headless: None });
            }
            let headless = karui_bench::headless::Headless::start()?;
            eprintln!("headless cage session: pid {}, private runtime dir", headless.cage_pid());
            Ok(Session { headless: Some(headless) })
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = visible;
            Ok(Session {})
        }
    }

    /// Puts the app inside the session (cage's display variables and the private D-Bus replace the
    /// desktop's). With `--visible` the app keeps the owner's session and bus.
    fn apply(&self, cmd: &mut Command) {
        #[cfg(target_os = "linux")]
        if let Some(h) = &self.headless {
            cmd.envs(h.env());
        }
        #[cfg(not(target_os = "linux"))]
        let _ = cmd;
    }

    /// The memory reading covers the app's own tree only: never cage, Xwayland or the session's
    /// placeholder client. Logged for every run.
    fn check_tree(&self, proc: &karui_bench::proc_tree::Spawned) -> Result<()> {
        #[cfg(target_os = "linux")]
        if let Some(h) = &self.headless {
            let tree = proc.tree_processes();
            h.check_excluded(&tree)?;
            eprintln!("  measured {} processes, none is cage (pid {}), Xwayland or the bus daemon (pid {})", tree.len(), h.cage_pid(), h.bus_pid());
        }
        #[cfg(not(target_os = "linux"))]
        let _ = proc;
        Ok(())
    }

    fn shutdown(&mut self) {
        #[cfg(target_os = "linux")]
        if let Some(h) = &mut self.headless {
            h.shutdown();
        }
    }
}

/// One launch of `cmd`: wait, read the tree's memory, kill the tree.
fn measure_launch(cmd: &[String], app_data: &Path, cache: &Path, session: &Session) -> Result<MemReading> {
    let (program, rest) = cmd.split_first().ok_or_else(|| anyhow!("--measure-only needs a command after --"))?;
    let env = env_with_dirs(app_data, cache);
    for (_, dir) in &env {
        std::fs::create_dir_all(dir)?;
    }
    let mut command = Command::new(program);
    command.args(rest).envs(env.iter().map(|(k, v)| (*k, v))).stdin(Stdio::null()).stdout(Stdio::null());
    session.apply(&mut command);
    guard_launch(&command)?;
    let mut proc = spawn(command).with_context(|| format!("spawning {program}"))?;
    std::thread::sleep(SETTLE);
    let mem = proc.tree_memory_mb();
    session.check_tree(&proc)?;
    proc.kill_tree();
    std::thread::sleep(Duration::from_secs(2));
    Ok(mem)
}

/// `--measure-only [--warm-root <dir>] -- <cmd> [args...]`: launch in a fresh isolated root, print
/// the tree's memory. With `--warm-root` the cache dir is `<dir>/xdg-cache` and one launch runs
/// first and is discarded.
fn measure_only(argv: &[String]) -> Result<()> {
    let (mut warm_root, mut visible, mut i) = (None, false, 0);
    while i < argv.len() && argv[i] != "--" {
        match argv[i].as_str() {
            "--warm-root" => {
                warm_root = Some(absolutize(Path::new(argv.get(i + 1).ok_or_else(|| anyhow!("--warm-root needs a value"))?))?);
                i += 2;
            }
            "--visible" => {
                visible = true;
                i += 1;
            }
            other => bail!("unknown argument {other} before --"),
        }
    }
    let cmd = argv.get(i + 1..).unwrap_or_default();
    let watch = RealCacheWatch::start();
    let mut session = Session::start(visible)?;
    let result = (|| -> Result<()> {
        // Cold: everything fresh. Warm: the second launch, so the cache dir and the config dir
        // (userData) persist from one discarded warm-up launch.
        let fresh = tempfile::tempdir()?;
        let (app_data, cache) = match &warm_root {
            Some(dir) => (dir.join("appdata"), dir.join("xdg-cache")),
            None => (fresh.path().join("appdata"), fresh.path().join("cache")),
        };
        if warm_root.is_some() {
            let warmup = measure_launch(cmd, &app_data, &cache, &session)?;
            eprintln!("(discarded warm-up: memory_mb={:.1})", warmup.mb);
        }
        let mem = measure_launch(cmd, &app_data, &cache, &session)?;
        println!("condition={}", if warm_root.is_some() { "warm" } else { "cold" });
        println!("memory_mb={:.1}", mem.mb);
        eprintln!("({} over the process tree)", mem.kind);
        if let Some(w) = &watch {
            w.verify()?;
        }
        Ok(())
    })();
    session.shutdown();
    result
}

fn exit_info(status: &std::process::ExitStatus) -> ExitInfo {
    #[cfg(unix)]
    let signal = std::os::unix::process::ExitStatusExt::signal(status);
    #[cfg(not(unix))]
    let signal = None;
    ExitInfo { code: status.code(), signal }
}

fn summarize_condition(all: &[RunResult], condition: Condition, only: Option<Engine>) -> ConditionSummary {
    let pick = |e: Engine| all.iter().filter(|r| r.engine == e && r.condition == condition).cloned().collect::<Vec<_>>();
    ConditionSummary {
        condition,
        karui: summarize(&pick(Engine::Karui)),
        electron: (only != Some(Engine::Karui)).then(|| summarize(&pick(Engine::Electron))),
    }
}

fn main() -> Result<()> {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    if argv.first().map(String::as_str) == Some("--measure-only") {
        return measure_only(&argv[1..]).inspect_err(|e| eprintln!("{e:#}"));
    }
    if argv.first().map(String::as_str) == Some("--idle-cpu") {
        return idle_cpu(&argv[1..]).inspect_err(|e| eprintln!("{e:#}"));
    }
    let args = parse_args(argv).unwrap_or_else(|e| {
        eprintln!("{USAGE}\n{e}");
        std::process::exit(2);
    });
    // Read before any launch, so a wrong path does not cost a whole bench.
    let baseline = args.baseline.as_deref().map(read_baseline).transpose()?;
    std::fs::create_dir_all(&args.out)?;
    let watch = RealCacheWatch::start();
    let mut session = Session::start(args.visible)?;
    let outcome = run_bench(&args, baseline.as_ref(), &session);
    session.shutdown();
    // A run that touched the owner's real cache dir is not a valid run, whatever else it did.
    let touched = watch.as_ref().map_or(Ok(()), RealCacheWatch::verify);
    outcome.and(touched)
}

fn run_bench(args: &Args, baseline: Option<&(Summary, Summary)>, session: &Session) -> Result<()> {
    let engines: Vec<Engine> = match args.only {
        Some(e) => vec![e],
        None => vec![Engine::Karui, Engine::Electron],
    };
    // Alternate who goes first, so drift in the machine's load hits both engines alike.
    let ordered = |i: usize| -> Vec<Engine> {
        let mut v = engines.clone();
        if i % 2 == 1 {
            v.reverse();
        }
        v
    };
    let mut all: Vec<RunResult> = Vec::new();
    let mut warmups: Vec<RunResult> = Vec::new();
    // Interactive re-takes per engine (KarUI, Electron).
    let retries = std::cell::Cell::new((0usize, 0usize));
    // One run, with its interactive re-takes if any: every attempt is returned (and recorded).
    let attempt = |engine: Engine, condition: Condition, run: &mut dyn FnMut() -> Result<RunResult>| {
        let attempts = run_with_retries(|| {
            run().unwrap_or_else(|e| {
                eprintln!("run failed: {e:#}");
                RunResult::failed(engine, condition, format!("{e:#}"))
            })
        });
        let n = retry_count(&attempts);
        if n > 0 {
            eprintln!("{engine:?}: launched {n} more time(s) to re-take the interactive samples");
            let (k, e) = retries.get();
            retries.set(if engine == Engine::Karui { (k + n, e) } else { (k, e + n) });
        }
        attempts
    };
    if args.cold {
        for i in 0..args.runs {
            for engine in ordered(i) {
                eprintln!("cold run {}/{} {:?}", i + 1, args.runs, engine);
                all.extend(attempt(engine, Condition::Cold, &mut || run_once(args, engine, None, session)));
            }
        }
    }
    if args.warm {
        let store_dir = args.out.join("warm");
        // A stale store from an earlier run would make the first warm-up warm already.
        if store_dir.exists() {
            std::fs::remove_dir_all(&store_dir)?;
        }
        let store = WarmStore::new(&store_dir)?;
        for &engine in &engines {
            eprintln!("warm-up (discarded) {engine:?}");
            for r in attempt(engine, Condition::Warm, &mut || run_once(args, engine, Some(&store), session)) {
                eprintln!("warm-up {engine:?}: {}", serde_json::to_string(&r)?);
                warmups.push(r);
            }
        }
        for i in 0..args.runs {
            for engine in ordered(i) {
                eprintln!("warm run {}/{} {:?}", i + 1, args.runs, engine);
                all.extend(attempt(engine, Condition::Warm, &mut || run_once(args, engine, Some(&store), session)));
            }
        }
    }
    let lines: Vec<String> = all.iter().map(serde_json::to_string).collect::<Result<_, _>>()?;
    std::fs::write(args.out.join("runs.jsonl"), lines.join("\n") + "\n")?;
    let lines: Vec<String> = warmups.iter().map(serde_json::to_string).collect::<Result<_, _>>()?;
    std::fs::write(args.out.join("warmup.jsonl"), lines.join("\n") + "\n")?;
    let warm = args.warm.then(|| summarize_condition(&all, Condition::Warm, args.only));
    let cold = args.cold.then(|| summarize_condition(&all, Condition::Cold, args.only));
    let (karui_retries, electron_retries) = retries.get();
    if let Some(ConditionSummary { karui, electron: Some(electron), .. }) = &warm {
        let summary = BenchSummary { karui: karui.clone(), electron: electron.clone() };
        std::fs::write(args.out.join("summary.json"), serde_json::to_string_pretty(&summary)? + "\n")?;
    }
    let header = header(args) + &retries_line(karui_retries, electron_retries);
    let md = render_gate_report(args.gate, &header, warm.as_ref(), cold.as_ref(), baseline, args.tolerance)
        + &profile_table(&all)
        + &typing_trace_table(&all)
        + &raw_table(&all);
    std::fs::write(args.out.join("report.md"), &md)?;
    println!("{md}");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn argv(out: &str) -> Vec<String> {
        ["--karui", "bin/karui", "--karui-app", "app", "--electron", "e/electron", "--electron-app", "eapp", "--profile", "p", "--out", out]
            .iter()
            .map(|s| s.to_string())
            .collect()
    }

    #[test]
    fn relative_paths_become_absolute_and_so_do_env_values() {
        let args = parse_args(argv("results/rel-out")).unwrap();
        for p in [&args.out, &args.karui, &args.karui_app, &args.electron, &args.electron_app, &args.profile] {
            assert!(p.is_absolute(), "{}", p.display());
        }
        let store = WarmStore::new(&args.out.join("warm")).unwrap();
        let root = args.out.join("run");
        let env = run_env(&root, Condition::Warm, Some((&store, Engine::Karui)));
        assert!(env.iter().all(|(_, v)| v.is_absolute()));
        let _ = std::fs::remove_dir_all(&args.out);
        let mut cmd = Command::new("true");
        cmd.envs(env.iter().map(|(k, v)| (*k, v)));
        // The out dir sits under the repo, outside the owner's real dirs, so the guard passes.
        guard_launch(&cmd).unwrap();
    }

    #[test]
    fn a_relative_isolation_value_is_rejected_at_launch() {
        let mut cmd = Command::new("true");
        for (k, v) in [("XDG_CONFIG_HOME", "/tmp/x/c"), ("APPDATA", "/tmp/x/c"), ("LOCALAPPDATA", "/tmp/x/k"), ("XDG_CACHE_HOME", "rel/cache")] {
            cmd.env(k, v);
        }
        let err = guard_launch(&cmd).unwrap_err();
        assert!(err.to_string().contains("not absolute"), "{err}");
    }

    fn words(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn idle_cpu_args_parse_and_default_to_three_runs() {
        let base = words(&["--karui", "bin/karui", "--karui-app", "app", "--profile", "p"]);
        let a = parse_idle_args(base.clone()).unwrap();
        assert_eq!((a.runs, a.settle_s, a.window_s, a.baseline_pct), (3, 15, 20, None));
        assert!(a.karui.is_absolute() && a.karui_app.is_absolute() && a.profile.is_absolute());
        let mut more = base.clone();
        more.extend(words(&["--runs", "1", "--settle-s", "2", "--window-s", "3", "--baseline-pct", "97.1"]));
        let a = parse_idle_args(more).unwrap();
        assert_eq!((a.runs, a.settle_s, a.window_s, a.baseline_pct), (1, 2, 3, Some(97.1)));
        assert!(parse_idle_args(words(&["--karui", "k"])).is_err());
        for bad in [["--runs", "0"], ["--window-s", "0"], ["--electron", "e"]] {
            let mut args = base.clone();
            args.extend(words(&bad));
            assert!(parse_idle_args(args).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn gate_and_baseline_args() {
        let a = parse_args(argv("results/gate")).unwrap();
        assert_eq!((a.gate, a.baseline), (GateKind::Spike, None));
        let mut args = argv("results/gate");
        args.extend(words(&["--gate", "speed", "--baseline", "bench/baselines/a0.json"]));
        let a = parse_args(args).unwrap();
        assert_eq!(a.gate, GateKind::Speed);
        assert!(a.baseline.unwrap().is_absolute());
        let mut args = argv("results/gate");
        args.extend(words(&["--baseline", "a0.json"]));
        assert!(parse_args(args).is_err(), "--baseline only means something to the speed gate");
        let mut args = argv("results/gate");
        args.extend(words(&["--gate", "parity"]));
        assert!(parse_args(args).is_err());
    }

    #[test]
    fn idle_cpu_needs_the_pulse_dot_stage() {
        let stage = tempfile::tempdir().unwrap();
        let says = |want: &str| {
            let err = check_pulse_stage(stage.path()).unwrap_err();
            assert!(format!("{err:#}").contains(want), "{err:#}");
        };
        says("stage.json");
        // What stage-hml.mjs writes without --pulse-dot.
        std::fs::write(stage.path().join("stage.json"), r#"{"hmlCommit":"c6b247d","builtAt":"x"}"#).unwrap();
        says("--pulse-dot");
        // The whole mode refuses it, before anything is launched.
        #[cfg(target_os = "linux")]
        {
            let dir = stage.path().display().to_string();
            let err = idle_cpu(&words(&["--karui", "k", "--karui-app", &dir, "--profile", "p"])).unwrap_err();
            assert!(err.to_string().contains("--pulse-dot"), "{err:#}");
        }
        std::fs::write(stage.path().join("stage.json"), r#"{"hmlCommit":"c6b247d","builtAt":"x","pulseDot":true}"#).unwrap();
        check_pulse_stage(stage.path()).unwrap();
    }
}
