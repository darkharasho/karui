// What windows.mjs asks of Windows: whether it may run here, what is installed and what runs. HML
// uses the real user's folders and registry there, as Electron takes no others, so everything in
// them is this program's own only because `checkMachine` found none of it before.
import { execFile, spawn } from 'node:child_process'
import { closeSync, existsSync, mkdirSync, openSync, readFileSync, rmSync } from 'node:fs'
import { createConnection } from 'node:net'
import { dirname, join, win32 } from 'node:path'
import { fileURLToPath } from 'node:url'
import { promisify } from 'node:util'
import { PATIENCE, dataFolder, redact, waitFor } from './lib.mjs'

/**
 * HML's folders of the user whose home folder is `home`. It is installed in `install`, unless given
 * where the installer puts it by itself, which without links is `real`.
 */
export function placesOf(home, { install = join(home, 'AppData/Local/Programs/hml'), real = install } = {}) {
  const local = join(home, 'AppData/Local')
  return {
    home,
    install,
    real,
    data: dataFolder(home),
    /** electron-updater's downloads, and the copy of the installer that installed HML. */
    updater: join(local, 'hml-updater'),
    /** KarUI's record of its launches, and the installer karui-rescue downloaded. */
    karui: join(local, 'karui'),
    games: join(home, 'Games')
  }
}

/** Throws unless this is a Windows that may be changed and has no HML. Looks at `env` before all else. */
export function checkMachine({ env, platform, places, exists = existsSync }) {
  if (env.KARUI_DISPOSABLE_WINDOWS !== '1') {
    throw new Error("this installs and removes HML, deletes its data, and changes the registry, the firewall and the trusted certificates. It is for a Windows that is thrown away afterwards; there, set KARUI_DISPOSABLE_WINDOWS=1")
  }
  if (platform !== 'win32') throw new Error('this needs Windows')
  const { home, real, ...own } = places
  const found = Object.values(own).filter((path) => exists(path))
  if (found.length) throw new Error(`there is an HML here, or what one left: ${found.join(', ')}. This needs a Windows without`)
}

/** The cases that need the signed packages. */
const NEED_SIGNED = ['signed', 'signed-back']

/** The folders of the signed packages of two channels: `signed`, which is karui's, and electron's beside it. */
export const signedFolders = (signed) => ({ karui: signed, electron: join(dirname(signed), 'electron') })

/**
 * The cases to run: `only`, or those of `all` that can be. With `signed` given, even if empty, both of its
 * folders have to be there, so that no case that needs them is left out because they are missing.
 */
export function chooseCases({ all, only, signed, exists = existsSync }) {
  if (signed !== undefined) {
    for (const [channel, folder] of Object.entries(signedFolders(signed))) {
      const file = join(folder, `${channel}.yml`)
      if (!exists(file)) throw new Error(`--signed: there is no ${file}`)
    }
  }
  const chosen = only ?? all.filter((name) => signed !== undefined || !NEED_SIGNED.includes(name))
  const unknown = chosen.filter((name) => !all.includes(name))
  if (unknown.length) throw new Error(`no case ${unknown.join(', ')}; there are ${all.join(', ')}`)
  const needs = signed === undefined && chosen.find((name) => NEED_SIGNED.includes(name))
  if (needs) throw new Error(`the case ${needs} needs --signed`)
  return chosen
}

/**
 * What to print about a case that failed with `error`, without `secrets`. If `quiet`, only where it was:
 * then a message, a diff or `state` could have the publisher's name in it.
 */
export function failureLines({ error, state, secrets, quiet }) {
  const { message, stack } = error
  // The message is the first part of it.
  const calls = stack.slice(stack.indexOf(message) + message.length).split('\n').filter((line) => /^\s+at .*windows\.mjs/.test(line)).slice(0, 4)
  if (quiet) {
    const places = calls.map((line) => `windows.mjs:${/windows\.mjs:(\d+)/.exec(line)?.[1]}`)
    return [`  what failed isn't shown, as it could name the publisher; it was at ${places.join(', ') || 'an unknown place'}`]
  }
  return [`  ${redact(message, secrets)}`, ...(state ? [`    ${redact(state, secrets)}`] : []), ...calls]
}

/**
 * What to say at the end about the cases called `all`, of which `only` were run and `failed` failed:
 * one that wasn't run is never left out.
 */
export function summary({ all, only, failed, signed }) {
  const left = all.filter((name) => !only.includes(name))
  const lines = left.map((name) => `skipped ${name}${NEED_SIGNED.includes(name) && !signed ? ' (no --signed)' : ''}`)
  const passed = only.length - failed.length
  const counts = [`${passed} of ${all.length} cases ok`, ...(failed.length ? [`${failed.length} failed`] : []), ...(left.length ? [`${left.length} not run`] : [])]
  return [...lines, `update-chain: ${counts.join(', ')}`]
}

/**
 * Runs `script` in Windows PowerShell with `job` as `$job`, and returns what it writes. It is given
 * encoded, and the job in the environment, so that nothing needs quoting.
 */
export function powershell(script, job = {}) {
  const text = `
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)
$job = $env:HML_CHAIN_JOB | ConvertFrom-Json
${script}`
  // PowerShell 7's modules, which it names here, don't load in this one.
  const { PSModulePath, ...env } = process.env
  const args = ['-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass', '-EncodedCommand', Buffer.from(text, 'utf16le').toString('base64')]
  return new Promise((done, fail) => {
    const options = { env: { ...env, HML_CHAIN_JOB: JSON.stringify(job) }, windowsHide: true, maxBuffer: 1 << 26 }
    execFile('powershell.exe', args, options, (error, stdout, stderr) => (error ? fail(new Error(`PowerShell: ${stderr.trim() || error.message}`)) : done(stdout)))
  })
}

const ask = async (script, job) => JSON.parse(await powershell(`${script} | ConvertTo-Json -Depth 4 -Compress`, job))

/** Every process whose program Windows tells us: `pid`, `exe` and `command`, its command line. */
export async function processes() {
  const found = await ask('@{ all = @(Get-CimInstance Win32_Process | Where-Object ExecutablePath | ForEach-Object { @{ pid = $_.ProcessId; exe = $_.ExecutablePath; command = [string]$_.CommandLine } }) }')
  return found.all
}

const isIn = (exe, folder) => win32.normalize(exe).toLowerCase().startsWith(`${win32.normalize(folder).toLowerCase()}\\`)
// Windows gives a program's path without links, or as it was started.
const isInstalled = ({ exe }, { install, real }) => isIn(exe, install) || isIn(exe, real)

/** HML's processes of either engine, its installers and its rescue program. */
export const ownProcesses = (all, places) => [...all.filter((process) => isInstalled(process, places)), ...installers(all, places)]

/** HML's main processes, of either engine, without those of `hml --cli`. */
export const mainProcesses = (all, places) =>
  all.filter((process) => isInstalled(process, places) && win32.basename(process.exe).toLowerCase() === 'hml.exe' && !/ --(type=|cli\b)/.test(process.command))

/** The installers that run, downloaded by an update or by karui-rescue. */
export const installers = (all, places) => all.filter(({ exe }) => isIn(exe, places.updater) || isIn(exe, places.karui))

/**
 * What Windows has on record about the HML in `folder`: its `entries` under installed apps, of
 * this user and of the machine, and the `shortcuts` on the desktop and in the Start menu.
 */
export function installRecord(folder) {
  const script = `
$roots = 'HKCU:\\Software', 'HKLM:\\Software', 'HKLM:\\Software\\WOW6432Node'
$isHere = { param($text) ([string]$text).IndexOf($job.folder, [StringComparison]::OrdinalIgnoreCase) -ge 0 }
$entries = @(foreach ($root in $roots) {
  Get-ChildItem "$root\\Microsoft\\Windows\\CurrentVersion\\Uninstall" -ErrorAction Ignore | ForEach-Object {
    $entry = Get-ItemProperty -LiteralPath $_.PSPath
    if ($entry.DisplayName -like 'HML*' -or (& $isHere $entry.UninstallString)) {
      @{ key = $_.Name; name = $entry.DisplayName; version = $entry.DisplayVersion; uninstall = $entry.UninstallString }
    }
  }
})
$shell = New-Object -ComObject WScript.Shell
$shortcuts = @(foreach ($place in 'Desktop', 'Programs', 'CommonDesktopDirectory', 'CommonPrograms') {
  $path = [Environment]::GetFolderPath($place)
  if ($path) {
    Get-ChildItem -LiteralPath $path -Filter *.lnk -Recurse -ErrorAction Ignore | ForEach-Object {
      $target = $shell.CreateShortcut($_.FullName).TargetPath
      if ($_.BaseName -eq 'HML' -or (& $isHere $target)) { @{ place = $place; file = $_.FullName; target = $target } }
    }
  }
})
@{ entries = $entries; shortcuts = $shortcuts }`
  return ask(script, { folder: win32.normalize(folder) })
}

/**
 * What this user has registered for links that begin with `scheme`: the `command`, and whether it is
 * marked as one for links. Null if there is nothing.
 */
export function handlerOf(scheme) {
  return ask(`
$key = "HKCU:\\Software\\Classes\\$($job.scheme)"
$result = if (Test-Path -LiteralPath $key) {
  $command = Get-Item -LiteralPath "$key\\shell\\open\\command" -ErrorAction Ignore
  @{ command = $(if ($command) { $command.GetValue('') }); isUrl = $null -ne (Get-Item -LiteralPath $key).GetValue('URL Protocol') }
}
$(if ($result) { $result } else { 'none' })`, { scheme }).then((found) => (found === 'none' ? null : found))
}

export const forgetHandler = (scheme) =>
  // Removing one that isn't there would fail, whatever -ErrorAction says.
  powershell('$key = "HKCU:\\Software\\Classes\\$($job.scheme)"; if (Test-Path -LiteralPath $key) { Remove-Item -LiteralPath $key -Recurse }', { scheme })

/** Has Windows open `link`, as a browser does: it finds the program by itself. */
export const openLink = (link) => powershell('Start-Process -FilePath $job.link', { link })

/**
 * The SHA-256 of the key in the `Local State` at `file`, which secrets are encrypted with. Of the key
 * itself, as Windows protects the same one in other bytes each time.
 */
export async function keyHash(file) {
  const encrypted = JSON.parse(readFileSync(file, 'utf8')).os_crypt?.encrypted_key
  if (!encrypted) throw new Error(`${file} has no key`)
  return (await powershell(`Add-Type -AssemblyName System.Security
$bytes = [Convert]::FromBase64String($job.encrypted)
$key = [Security.Cryptography.ProtectedData]::Unprotect($bytes[5..($bytes.Length - 1)], $null, 'CurrentUser')
-join ([Security.Cryptography.SHA256]::Create().ComputeHash($key) | ForEach-Object { $_.ToString('x2') })`, { encrypted })).trim()
}

const RULE = 'HML update chain'

/** Keeps an HML in any of `folders` off the network. Windows never filters 127.0.0.1, where the feed is. */
export const blockNetwork = (folders) =>
  powershell(`Set-NetFirewallProfile -All -Enabled True
foreach ($program in $job.programs) {
  New-NetFirewallRule -DisplayName $job.rule -Direction Outbound -Action Block -Program $program | Out-Null
}`, { rule: RULE, programs: folders.map((folder) => win32.join(win32.normalize(folder), 'hml.exe')) })

export const unblockNetwork = () => powershell('Get-NetFirewallRule | Where-Object DisplayName -eq $job.rule | Remove-NetFirewallRule', { rule: RULE })

/** The name on `signForTest`'s certificate. */
export const SIGNER = 'HML update chain'

/**
 * Signs `file` with a new certificate, which nobody else has the key of and which this machine
 * trusts if `trust`. Returns the certificate's thumbprint, for `forget`.
 */
export async function signForTest(file, { trust }) {
  const script = `
$rsa = [Security.Cryptography.RSA]::Create(2048)
$request = [Security.Cryptography.X509Certificates.CertificateRequest]::new('CN=${SIGNER}', $rsa, [Security.Cryptography.HashAlgorithmName]::SHA256, [Security.Cryptography.RSASignaturePadding]::Pkcs1)
$usage = [Security.Cryptography.OidCollection]::new()
$usage.Add([Security.Cryptography.Oid]::new('1.3.6.1.5.5.7.3.3')) | Out-Null
$request.CertificateExtensions.Add([Security.Cryptography.X509Certificates.X509EnhancedKeyUsageExtension]::new($usage, $false))
$made = $request.CreateSelfSigned([DateTimeOffset]::Now.AddHours(-1), [DateTimeOffset]::Now.AddDays(1))
$certificate = [Security.Cryptography.X509Certificates.X509Certificate2]::new($made.Export('Pfx', 'x'), 'x')
if ($job.trust) {
  $store = [Security.Cryptography.X509Certificates.X509Store]::new('Root', 'LocalMachine')
  $store.Open('ReadWrite')
  $store.Add([Security.Cryptography.X509Certificates.X509Certificate2]::new($certificate.RawData))
  $store.Close()
}
$signature = Set-AuthenticodeSignature -LiteralPath $job.file -Certificate $certificate -HashAlgorithm SHA256
$result = @{ status = [string]$signature.Status; isSigned = $null -ne $signature.SignerCertificate; thumbprint = $certificate.Thumbprint }
# Windows keeps the key in a file until then.
$certificate.Reset()
$result`
  const { status, isSigned, thumbprint } = await ask(script, { file: win32.normalize(file), trust })
  if (!isSigned || (trust && status !== 'Valid')) {
    if (trust) await forget(thumbprint)
    throw new Error(`${file} could not be signed: ${status}`)
  }
  return thumbprint
}

/** Has this machine not trust the certificate any more. */
export const forget = (thumbprint) =>
  powershell(`$store = [Security.Cryptography.X509Certificates.X509Store]::new('Root', 'LocalMachine')
$store.Open('ReadWrite')
foreach ($certificate in $store.Certificates.Find('FindByThumbprint', $job.thumbprint, $false)) { $store.Remove($certificate) }
$store.Close()`, { thumbprint })

/** Saves a picture of the whole screen in `file`. */
export const takePicture = (file) =>
  powershell(`Add-Type -AssemblyName System.Windows.Forms, System.Drawing
$screen = [Windows.Forms.SystemInformation]::VirtualScreen
$picture = [Drawing.Bitmap]::new($screen.Width, $screen.Height)
$graphics = [Drawing.Graphics]::FromImage($picture)
$graphics.CopyFromScreen($screen.Location, [Drawing.Point]::Empty, $screen.Size)
$picture.Save($job.file)`, { file: win32.normalize(file) })

const guarded = (job) => ({
  args: ['-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', fileURLToPath(new URL('../../packages/packager/test/fixtures/guarded.ps1', import.meta.url))],
  env: { GUARDED_JOB: JSON.stringify(job) }
})

/**
 * What to start so that `program`, and what it starts, has no debug privilege: with that an
 * administrator may end any process, and so `protect` would do nothing.
 */
export const withoutDebug = (program) => ({ file: 'pwsh.exe', ...guarded({ program, arguments: '' }) })

/**
 * Lets nobody end process `pid`: they see that it is there and no more. That is what a user may do with an
 * app that runs as administrator.
 */
export async function protect(pid) {
  const { args, env } = guarded({ pid, sddl: 'D:(A;;0x1000;;;WD)' })
  await promisify(execFile)('pwsh.exe', args, { env: { ...process.env, ...env }, windowsHide: true })
}

/** Whether process `pid` runs, also if it is one we may not end. */
export function isRunning(pid) {
  try {
    return process.kill(pid, 0)
  } catch (error) {
    return error.code === 'EPERM'
  }
}

/** What the hooks write in `folder`, and what is asked of them. */
export function openChain(folder) {
  rmSync(folder, { recursive: true, force: true })
  mkdirSync(folder, { recursive: true })
  const text = (name) => (existsSync(join(folder, name)) ? readFileSync(join(folder, name), 'utf8') : '')
  const asked = []
  let isForgotten = false
  return {
    folder,
    /** What `ask` asked, without what may be secret in it. */
    asked,
    /** Every event so far, or those called `event`. */
    journal(event) {
      const all = text('journal').split('\n').filter(Boolean).map((line) => JSON.parse(line))
      return event ? all.filter((entry) => entry.event === event) : all
    },
    /** What the programs said that `start` started. An installer's HML says it to nobody. */
    output: () => (isForgotten ? '' : text('output')),
    /** From now on `output` gives nothing, whatever still runs and says more. */
    forgetOutput() {
      isForgotten = true
    },
    start(file, args = [], env = {}) {
      const output = openSync(join(folder, 'output'), 'a')
      const child = spawn(file, args, { env: { ...process.env, HML_CHAIN_DIR: folder, ...env }, stdio: ['ignore', output, output] })
      closeSync(output)
      child.on('error', () => {})
      child.unref()
      return child.pid
    },
    /** Asks the hook in the HML with process id `pid`. */
    ask(pid, request, params = {}) {
      asked.push({ at: Date.now(), pid, request, channel: params.channel })
      return new Promise((done, fail) => {
        const connection = createConnection(process.platform === 'win32' ? `\\\\.\\pipe\\hml-chain-${pid}` : join(folder, `${pid}.sock`))
        let answer = ''
        connection.setEncoding('utf8')
        connection.setTimeout(PATIENCE, () => connection.destroy(new Error(`no answer to ${request}`)))
        connection.on('connect', () => connection.write(JSON.stringify({ request, ...params }) + '\n'))
        connection.on('data', (chunk) => (answer += chunk))
        connection.on('error', fail)
        connection.on('close', () => {
          if (!answer) return fail(new Error(`the app ended before it answered ${request}`))
          const { value, error } = JSON.parse(answer)
          return error === undefined ? done(value) : fail(new Error(`${request}: ${error}`))
        })
      })
    }
  }
}

/** Ends the processes `ownProcesses` finds, and waits until there are none. */
export async function endOwn(places) {
  await waitFor(async () => {
    const left = ownProcesses(await processes(), places)
    for (const { pid } of left) {
      try {
        process.kill(pid, 'SIGKILL')
      } catch {
        // It has just ended.
      }
    }
    return left.length === 0
  }, 60_000, 'HML and its installers to end')
}
