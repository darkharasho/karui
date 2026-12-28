#requires -Version 7
<#
The whole-app gate on a real Windows GPU: KarUI against Electron running HML, warm and cold.
Made for Titan (a Windows 11 mini PC with a Radeon 780M), where an agent runs it from a checkout of
the commit to measure:

  pwsh -File scripts\titan-bench.ps1 [-Runs 6] [-Gate speed|spike] [-Baseline <summary.json>] [-StageOnly]

It must run in the signed-in desktop session (a sai-rs agent chat does; a plain ssh shell does not):
the bench opens windows and needs the GPU. Leave Titan alone while it runs. Needs Node, Rust, LLVM
and MozTools set up as in ci.yml's Windows job. -StageOnly builds and stages without benching, for
trying the app by hand.
-Baseline is the speed gate's A0 summary.json (a path from the repo root), for the half-gap rule.
Results: conditions.txt, report.md and summary.json in results/<OutName>. An INCOMPLETE, HALF-GAP or NO-GO verdict is in
report.md; the exit code only says whether the bench ran.
#>
param(
  [int]$Runs = 6,
  # A commit on darkharasho/hml's karui branch (O3); re-pin after a rebase.
  [string]$HmlSha = '420442defe7466a55f2a8b64889da2c51ab55d06',
  [string]$OutName = 'titan-gpu',
  [ValidateSet('speed', 'spike')]
  [string]$Gate = 'speed',
  [string]$Baseline,
  # Shared by every checkout, so a fresh worktree doesn't build SpiderMonkey again.
  [string]$CacheDir = (Join-Path $env:LOCALAPPDATA 'karui-titan'),
  [switch]$StageOnly
)
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
Set-Location (Split-Path $PSScriptRoot)
if ((Get-Process -Id $PID).SessionId -eq 0) {
  throw 'This is not the signed-in desktop session (ssh runs in session 0), so there is no desktop or GPU.'
}

if ($Baseline) {
  if ($Gate -ne 'speed') { throw '-Baseline needs -Gate speed' }
  if (-not (Test-Path $Baseline)) { throw "no baseline at $Baseline" }
}

$env:CARGO_TARGET_DIR = Join-Path $CacheDir 'target'
cargo build --release -p karui-host -p karui-bench
$bin = Join-Path $env:CARGO_TARGET_DIR 'release'

$hml = Join-Path $CacheDir 'hml'
if (-not (Test-Path (Join-Path $hml '.git'))) { git clone --quiet https://github.com/darkharasho/hml.git $hml }
git -C $hml fetch --quiet origin karui $HmlSha
git -C $hml checkout --quiet --force --detach $HmlSha
$PSNativeCommandUseErrorActionPreference = $false
git -C $hml merge-base --is-ancestor $HmlSha origin/karui
if ($LASTEXITCODE) { Write-Warning "$HmlSha is not on darkharasho/hml's karui branch (rebased?): pin its new head" }
$PSNativeCommandUseErrorActionPreference = $true

Push-Location $hml
try { npm ci } finally { Pop-Location }
npm ci
node scripts/stage-hml.mjs --hml $hml --ref $HmlSha
# PowerShell only waits for a program with windows when its output goes on.
& "$bin\karui.exe" --smoke | Out-Default
if ($StageOnly) { Write-Output "Built $bin\karui.exe; staged target\stage"; exit 0 }

$out = "results/$OutName"
if (Test-Path $out) { Remove-Item -Recurse -Force $out }
New-Item -ItemType Directory -Force $out | Out-Null
$os = Get-CimInstance Win32_OperatingSystem
# The GPU line names adapters only (no serials or user names).
$gpus = (Get-CimInstance Win32_VideoController | ForEach-Object { "$($_.Name) (driver $($_.DriverVersion))" }) -join '; '
@(
  'Measured on a real GPU: Titan (Acemagic X3, Ryzen 7 H 255, Radeon 780M iGPU), built on Titan.'
  'Linux-only levers do not apply here (Vulkan pin, wgpu pipeline cache, glibc allocator); these are KarUI numbers without them.'
  "Runs on Titan's signed-in desktop (--visible). Gate evaluated on warm runs; cold reported beside it."
  "gpu: $gpus"
  "gate: $Gate$(if ($Baseline) { ", baseline $(Split-Path -Leaf $Baseline)" })"
  "karui commit: $(git rev-parse --short HEAD)$(if (git status --porcelain --untracked-files=no) { ' with uncommitted changes' })"
  "hml commit: $HmlSha"
  "os: $($os.Caption) ($($os.BuildNumber))"
  "date: $((Get-Date).ToUniversalTime().ToString('yyyy-MM-ddTHH:mm:ssZ'))"
) | Set-Content "$out/conditions.txt"

$baselineArgs = @(if ($Baseline) { '--baseline'; $Baseline })
& "$bin\karui-bench.exe" --karui "$bin\karui.exe" --karui-app target/stage/karui `
  --electron "$hml\node_modules\electron\dist\electron.exe" --electron-app target/stage/electron `
  --profile bench/fixtures/hml-profile --runs $Runs --gate $Gate @baselineArgs --condition both --visible --out $out
Get-Content "$out/conditions.txt", "$out/report.md"
