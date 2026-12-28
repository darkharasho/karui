// Signs Windows programs with Azure Artifact Signing, through the PowerShell module electron-builder
// uses for it. electron-builder is given this file as its signing program, for two reasons: it
// always installs the newest version of the module, and prints what the module says, which has the
// certificate's subject in it.
import { spawnSync } from 'node:child_process'
import { basename } from 'node:path'

/** How electron-builder's process gets the options `sign` needs. */
export const OPTIONS_ENV = 'KARUI_SIGN_OPTIONS'

/**
 * `env` without the secrets of the signing account, for every program that doesn't sign: a build runs
 * code of many others. In any case, as Windows takes the names.
 */
export function withoutSecrets(env = process.env) {
  return Object.fromEntries(Object.entries(env).filter(([name]) => !/^azure_/i.test(name)))
}

// It pins the versions of the Microsoft tools it downloads itself.
const MODULE_VERSION = '0.5.8'

const SIGN = `
$version = '${MODULE_VERSION}'
if (-not (Get-Module -ListAvailable TrustedSigning | Where-Object Version -eq $version)) {
  # Windows PowerShell can lack what Install-Module needs; PowerShell 7 has no such provider to install.
  try { Install-PackageProvider -Name NuGet -MinimumVersion 2.8.5.201 -Force -Scope CurrentUser | Out-Null } catch {}
  Install-Module -Name TrustedSigning -RequiredVersion $version -Force -Repository PSGallery -Scope CurrentUser
}
Import-Module TrustedSigning -RequiredVersion $version
$options = @{}
$job.options.PSObject.Properties | ForEach-Object { $options[$_.Name] = $_.Value }
foreach ($file in $job.files) { Invoke-TrustedSigning @options -Files $file }
`
const STATUS = 'foreach ($file in $job.files) { [string](Get-AuthenticodeSignature -LiteralPath $file).Status }'

/** Runs `script` with `job` as `$job` and `env`. Returns the exit status, null if it can't run, and all output. */
export function powershell(script, job, env = withoutSecrets()) {
  const text = `
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$job = $env:KARUI_SIGN_JOB | ConvertFrom-Json
${script}`
  // Encoded, and the paths in the environment, so that nothing needs quoting.
  const args = ['-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'RemoteSigned', '-EncodedCommand', Buffer.from(text, 'utf16le').toString('base64')]
  const run = (program) => spawnSync(program, args, { env: { ...env, KARUI_SIGN_JOB: JSON.stringify(job) }, encoding: 'utf8', maxBuffer: 1 << 28 })
  let result = run('pwsh.exe')
  if (result.error?.code === 'ENOENT') result = run('powershell.exe')
  return { status: result.status, output: `${result.stdout ?? ''}${result.stderr ?? ''}` }
}

/**
 * Signs `files` with the account in `azureSignOptions` (electron-builder.yml's), and the credentials
 * in AZURE_TENANT_ID, AZURE_CLIENT_ID and AZURE_CLIENT_SECRET. Throws if that
 * fails, or Windows then doesn't find the signature of every file valid. `run` is `powershell`, or a stand-in for it.
 */
export function signFiles(files, azureSignOptions, run = powershell) {
  const { publisherName, endpoint, codeSigningAccountName, certificateProfileName, timestampRfc3161, timestampDigest, fileDigest, ...rest } =
    azureSignOptions
  const signed = run(SIGN, {
    files,
    options: {
      ...rest,
      Endpoint: endpoint,
      CodeSigningAccountName: codeSigningAccountName,
      CertificateProfileName: certificateProfileName,
      TimestampRfc3161: timestampRfc3161 ?? 'http://timestamp.acs.microsoft.com',
      TimestampDigest: timestampDigest ?? 'SHA256',
      FileDigest: fileDigest ?? 'SHA256'
    }
  }, process.env)
  if (signed.status !== 0) throw new Error(`signing failed (${signed.status})\n${errorCodes(signed.output)}`)
  const statuses = run(STATUS, { files }, withoutSecrets()).output.split(/\r?\n/)
  const unsigned = files.map((file, i) => [basename(file), statuses[i]?.trim() || 'unknown']).filter(([, status]) => status !== 'Valid')
  if (unsigned.length) throw new Error(`not signed: ${unsigned.map(([name, status]) => `${name} (${status})`).join(', ')}`)
}

/** What may be shown of a failure: only the codes in it, as any line can name the certificate. */
function errorCodes(output) {
  const codes = output.match(/\b(AADSTS\d+|0x8[0-9a-f]{7}|(Status|StatusCode|HTTP)\W{0,3}\d{3}|AuthenticationFailed|CredentialUnavailable\w*|Unauthorized|Forbidden|NotFound)\b/gi)
  return codes ? [...new Set(codes)].join('\n') : 'with no error code in the output'
}

/** The program electron-builder calls for each file it would sign (`win.signtoolOptions.sign`). */
export function sign({ path }) {
  signFiles([path], JSON.parse(process.env[OPTIONS_ENV]))
}

/**
 * Every form in which the name on the signing certificate is known, the one to use first:
 * WIN_PUBLISHER_NAME's, then the app's config's. Never print them.
 */
export function publisherNames({ builder }, env = process.env) {
  return [env.WIN_PUBLISHER_NAME?.trim(), builder.win?.azureSignOptions?.publisherName].flat().filter(Boolean)
}

/** `text` without `names`, plain or as JSON has them. */
export function withoutPublisher(text, names) {
  const forms = names.flatMap((name) => [JSON.stringify(name).slice(1, -1), name]).sort((a, b) => b.length - a.length)
  const pattern = (form) => new RegExp(form.replace(/[\\^$.*+?()[\]{}|/]/g, '\\$&'), 'giu')
  return forms.reduce((result, form) => result.replace(pattern(form), '<publisher>'), text)
}
