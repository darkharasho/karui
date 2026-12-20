use anyhow::{anyhow, bail, Context, Result};
use karui_bench::gate::GateKind;
use karui_bench::prepare::{prepare_electron_stage, prepare_karui_stage, write_probe, ProbeConfig};
use karui_bench::proc_tree::{spawn, MEM_KIND};
use karui_bench::report_server::ReportServer;
use karui_bench::{evaluate, render_markdown, summarize, verdict, Engine, ProbeReport, RunResult};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const PROBE_JS: &str = include_str!("../../../bench/probe.js");

/// The window is open and the first screen is up; memory is read this long after the report, the
/// same for both engines.
const SETTLE: Duration = Duration::from_secs(3);
/// A run that has not reported by now did not complete.
const REPORT_TIMEOUT: Duration = Duration::from_secs(45);

const USAGE: &str = "usage: karui-bench --karui <bin> --karui-app <dir> --electron <bin> --electron-app <dir> --profile <dir> [--runs 6] [--tolerance 0.05] [--gate spike] [--out <dir>]\n       karui-bench --measure-only -- <cmd> [args...]";

struct Args {
    karui: PathBuf,
    karui_app: PathBuf,
    electron: PathBuf,
    electron_app: PathBuf,
    profile: PathBuf,
    runs: usize,
    tolerance: f64,
    out: PathBuf,
}

fn parse_args(args: Vec<String>) -> Result<Args> {
    let mut it = args.into_iter();
    let (mut karui, mut karui_app, mut electron, mut electron_app, mut profile, mut out) =
        (None, None, None, None, None, None);
    let (mut runs, mut tolerance) = (6usize, 0.05f64);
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
                let kind = val()?;
                if kind != "spike" {
                    bail!("--gate {kind}: only the spike gate runs the whole app");
                }
            }
            "--out" => out = Some(PathBuf::from(val()?)),
            other => bail!("unknown argument {other}"),
        }
    }
    let need = |v: Option<PathBuf>, name: &str| v.ok_or_else(|| anyhow!("{name} is required"));
    Ok(Args {
        karui: need(karui, "--karui")?,
        karui_app: need(karui_app, "--karui-app")?,
        electron: need(electron, "--electron")?,
        electron_app: need(electron_app, "--electron-app")?,
        profile: need(profile, "--profile")?,
        runs,
        tolerance,
        out: out.unwrap_or_else(|| PathBuf::from(format!("results/{}-{}", today(), std::env::consts::OS))),
    })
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

fn run_once(args: &Args, engine: Engine) -> Result<RunResult> {
    // Everything the app can write lives under `root`, fresh for this run and gone after it.
    let root = tempfile::tempdir()?;
    let (stage, app_data, cache) = (root.path().join("stage"), root.path().join("appdata"), root.path().join("cache"));
    std::fs::create_dir_all(&cache)?;
    let expected_fetched_at = prepare_profile(&args.profile, &app_data, now_ms())?;
    let server = ReportServer::start()?;
    let (name, mut cmd) = match engine {
        Engine::Karui => {
            prepare_karui_stage(&args.karui_app, &stage)?;
            ("karui", Command::new(&args.karui))
        }
        Engine::Electron => {
            let config = ProbeConfig { t0_ms: 0, report_url: &server.url() };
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
        }
        Engine::Electron => {
            write_probe(&stage, PROBE_JS, &ProbeConfig { t0_ms: t0, report_url: &server.url() })?;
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
    // Both engines get the same profile, cache and config locations; the owner's real HML profile
    // is never touched.
    cmd.env("XDG_CONFIG_HOME", &app_data).env("XDG_CACHE_HOME", &cache).env("APPDATA", &app_data);
    cmd.stdin(Stdio::null()).stdout(Stdio::null());
    let mut proc = spawn(cmd).with_context(|| format!("spawning {name}"))?;
    let body = server.wait_report(REPORT_TIMEOUT);
    let mut result = RunResult { engine, report: None, mem_mb: None, timed_out: body.is_none(), fixture_used: true };
    if let Some(body) = &body {
        std::thread::sleep(SETTLE);
        result.mem_mb = Some(proc.tree_memory_mb().mb);
        match serde_json::from_str::<ProbeReport>(body) {
            Ok(r) => result.report = Some(r),
            Err(e) => eprintln!("{name}: unparseable report ({e}): {body}"),
        }
    } else {
        eprintln!("{name}: no report within {REPORT_TIMEOUT:?}");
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
    Ok(result)
}

fn header(args: &Args) -> String {
    let mut sys = sysinfo::System::new_all();
    sys.refresh_all();
    let cpu = sys.cpus().first().map_or("unknown".to_string(), |c| c.brand().trim().to_string());
    let karui_size = std::fs::metadata(&args.karui).map_or(0, |m| m.len());
    let electron_size = args.electron.parent().map_or(0, dir_size);
    format!(
        "# KarUI vs Electron spike gate (whole app, HML grid screen)\n\n- OS: {} {}\n- CPU: {} ({} threads)\n- RAM: {:.1} GB\n- Runs per engine: {}\n- Tolerance: {}\n- Memory kind: {}\n- KarUI binary size: {:.1} MB\n- Electron install size: {:.1} MB",
        sysinfo::System::name().unwrap_or_default(),
        sysinfo::System::os_version().unwrap_or_default(),
        cpu,
        sys.cpus().len(),
        sys.total_memory() as f64 / (1024.0 * 1024.0 * 1024.0),
        args.runs,
        args.tolerance,
        MEM_KIND,
        mb(karui_size),
        mb(electron_size),
    )
}

/// A per-run table of the raw numbers, so the spread behind each median is visible.
fn raw_table(all: &[RunResult]) -> String {
    let mut s = String::from("\n## Runs\n\n| Engine | Completed | Launch (ms) | Memory (MB) | JS errors |\n|---|---|---|---|---|\n");
    for r in all {
        let done = !r.timed_out && r.fixture_used && r.report.as_ref().is_some_and(|p| p.fail.is_none());
        let launch = r.report.as_ref().map_or("-".into(), |p| format!("{:.0}", p.grid_since_launch));
        let mem = r.mem_mb.map_or("-".into(), |m| format!("{m:.1}"));
        let errors = r.report.as_ref().map_or("-".into(), |p| p.errors.to_string());
        s.push_str(&format!("| {:?} | {} | {launch} | {mem} | {errors} |\n", r.engine, if done { "yes" } else { "no" }));
    }
    s
}

/// `--measure-only -- <cmd> [args...]`: launch, wait, print the tree's memory, kill the tree.
fn measure_only(cmd: &[String]) -> Result<()> {
    let (program, rest) = cmd.split_first().ok_or_else(|| anyhow!("--measure-only needs a command after --"))?;
    let mut command = Command::new(program);
    command.args(rest).stdin(Stdio::null()).stdout(Stdio::null());
    let mut proc = spawn(command).with_context(|| format!("spawning {program}"))?;
    std::thread::sleep(SETTLE);
    let mem = proc.tree_memory_mb();
    proc.kill_tree();
    println!("memory_mb={:.1}", mem.mb);
    eprintln!("({} over the process tree)", mem.kind);
    Ok(())
}

fn main() -> Result<()> {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    if argv.first().map(String::as_str) == Some("--measure-only") {
        let cmd = argv[1..].strip_prefix(&["--".to_string()]).unwrap_or(&argv[1..]);
        return measure_only(cmd).inspect_err(|e| eprintln!("{e:#}"));
    }
    let args = parse_args(argv).unwrap_or_else(|e| {
        eprintln!("{USAGE}\n{e}");
        std::process::exit(2);
    });
    std::fs::create_dir_all(&args.out)?;
    let mut all: Vec<RunResult> = Vec::new();
    for i in 0..args.runs {
        // Alternate who goes first, so drift in the machine's load hits both engines alike.
        let order = if i % 2 == 0 { [Engine::Karui, Engine::Electron] } else { [Engine::Electron, Engine::Karui] };
        for engine in order {
            eprintln!("run {}/{} {:?}", i + 1, args.runs, engine);
            let r = run_once(&args, engine).unwrap_or_else(|e| {
                eprintln!("run failed: {e:#}");
                RunResult { engine, report: None, mem_mb: None, timed_out: true, fixture_used: true }
            });
            all.push(r);
        }
    }
    let lines: Vec<String> = all.iter().map(serde_json::to_string).collect::<Result<_, _>>()?;
    std::fs::write(args.out.join("runs.jsonl"), lines.join("\n") + "\n")?;
    let pick = |e: Engine| all.iter().filter(|r| r.engine == e).cloned().collect::<Vec<_>>();
    let (k, e) = (summarize(&pick(Engine::Karui)), summarize(&pick(Engine::Electron)));
    let rows = evaluate(GateKind::Spike, &k, &e, args.tolerance);
    let md = render_markdown(&rows, &header(&args), verdict(GateKind::Spike, &k, &e, args.tolerance)) + &raw_table(&all);
    std::fs::write(args.out.join("report.md"), &md)?;
    println!("{md}");
    Ok(())
}
