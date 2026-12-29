<#
Builds the KarUI host for release on Windows, into a host dir for packages/packager:
  target\host-win\karui.exe         the host
  target\host-win\karui-rescue.exe  what offers the Electron version when the host can't start; it
                                    needs nothing beside it
  target\host-win\*.dll             the Visual C++ runtime the host needs, which not every computer has
  target\host-win\THIRD-PARTY-LICENSES.txt
                                    the licences of what is in the two programs (scripts\licences.mjs)

Usage: pwsh -File scripts\build-host-windows.ps1
It needs Node, and `npm ci` to have run.

The runtime is not linked into the host: the prebuilt SpiderMonkey is compiled for the shared one, and
the linker refuses the two together (LNK2038).
#>
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
Set-Location (Split-Path $PSScriptRoot)

$out = 'target\host-win'
$built = (cargo metadata --format-version 1 --no-deps | ConvertFrom-Json).target_directory

# First, as it takes seconds, and fails if something has no accepted licence.
$licences = Join-Path $built 'THIRD-PARTY-LICENSES.txt'
node scripts/licences.mjs --platform win --out $licences

cargo build --release --package karui-host --bin karui
$flags = 'CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS'
$before = [Environment]::GetEnvironmentVariable($flags)
[Environment]::SetEnvironmentVariable($flags, '-Ctarget-feature=+crt-static')
try { cargo build --profile rescue --package karui-rescue } finally { [Environment]::SetEnvironmentVariable($flags, $before) }

$vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
$studio = & $vswhere -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
$version = (Get-Content (Join-Path $studio 'VC\Auxiliary\Build\Microsoft.VCRedistVersion.default.txt')).Trim()
$runtime = Get-Item (Join-Path $studio "VC\Redist\MSVC\$version\x64\Microsoft.VC*.CRT")

if (Test-Path $out) { Remove-Item -Recurse $out }
New-Item -ItemType Directory $out | Out-Null
Copy-Item (Join-Path $built 'release\karui.exe'), (Join-Path $built 'rescue\karui-rescue.exe') $out
Copy-Item $licences $out
# karui-pack fails if the host needs another one.
foreach ($name in 'msvcp140.dll', 'vcruntime140.dll', 'vcruntime140_1.dll') { Copy-Item (Join-Path $runtime $name) $out }
Write-Output "Built $out"
