// Turns an app into its installer and update file with the app's own electron-builder, so that app
// id, desktop entry, icons and update files are the ones its releases have today.
import { spawnSync } from 'node:child_process'
import { cpSync, existsSync, mkdirSync, readdirSync, rmSync, writeFileSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { dump } from 'js-yaml'
import { executableName, productName } from './app-config.mjs'
import { brandExe, loadResedit } from './brand-win.mjs'
import { realPath, workFolder } from './folders.mjs'
import { compareVersions, isElf, maxGlibc } from './glibc.mjs'
import { importedDlls } from './pe.mjs'
import { OPTIONS_ENV, publisherNames, signFiles, withoutPublisher, withoutSecrets } from './sign-win.mjs'

/** Ubuntu 22.04's, the oldest supported system's. */
const MAX_GLIBC = '2.35'
export const CHANNELS = ['latest', 'karui', 'electron']

/**
 * The app's electron-builder config with only the names, version, feed and output replaced, and, for
 * Windows, `include`, the script the installer gets, and the signing: `publisher` is the certificate's
 * name, which electron-updater compares.
 */
export function builderConfig({ appConfig: { builder, version }, channel, feed, output, include, sign, publisher }) {
  const suffix = channel === 'latest' ? '' : `-${channel}`
  const feeds = feed ? [{ provider: 'generic', url: feed }] : [builder.publish ?? []].flat()
  if (!feeds.length) throw new Error('electron-builder.yml has no publish config, so the app could not update; pass --feed')
  return {
    ...builder,
    directories: { ...builder.directories, output },
    extraMetadata: { ...builder.extraMetadata, version },
    publish: feeds.map((entry) => (channel === 'latest' ? entry : { ...entry, channel })),
    // Else a version like 1.3.0-beta.1 names the update file and channel "beta".
    detectUpdateChannel: false,
    appImage: { ...builder.appImage, artifactName: `\${name}${suffix}-\${version}.\${ext}` },
    nsis: { ...builder.nsis, artifactName: `\${name}${suffix}-\${version}-setup.\${ext}`, ...(include && { include }) },
    ...(include && { win: windowsConfig(builder.win, { sign, publisher }) })
  }
}

function windowsConfig({ azureSignOptions, signtoolOptions, ...win } = {}, { sign, publisher }) {
  // Without a publisher's name in it an unsigned build can update to another one.
  if (!sign) return { ...win, signExecutable: false }
  return {
    ...win,
    forceCodeSigning: true,
    signtoolOptions: { sign: fileURLToPath(new URL('sign-win.mjs', import.meta.url)), signingHashAlgorithms: ['sha256'], publisherName: publisher }
  }
}

/**
 * What electron-updater reads in an installed app, from `config`, builderConfig's. electron-builder
 * writes it into an AppImage of a folder it is handed, but not into a Windows installer.
 */
export function updateConfig({ pkg }, config) {
  const publisher = config.win.signtoolOptions?.publisherName
  return {
    ...config.publish[0],
    updaterCacheDirName: `${pkg.name.toLowerCase()}-updater`,
    ...(publisher && { publisherName: [publisher].flat() })
  }
}

/** A file of the app's that electron-builder.yml names, looked for where electron-builder does. */
function buildResource({ builder, dir }, name) {
  return [resolve(dir, builder.directories?.buildResources ?? 'build', name), resolve(dir, name)].find((file) => existsSync(file))
}

/** The text of the script for the installer: the app's own, and KarUI's. */
export function installerInclude(appConfig) {
  const own = appConfig.builder.nsis?.include
  const found = buildResource(appConfig, own ?? 'installer.nsh')
  if (own && !found) throw new Error(`nsis.include in electron-builder.yml names ${own}, which does not exist`)
  const files = [...(found ? [found] : []), fileURLToPath(new URL('installer.nsh', import.meta.url))]
  // NSIS reads a file without the mark in the system's own encoding.
  return '\ufeff' + files.map((file) => `!include "${file}"\n`).join('')
}

/** Fails if the host or a library beside it needs a newer glibc than the oldest supported one. */
function checkGlibc(unpacked) {
  for (const dir of [unpacked, join(unpacked, 'lib')]) {
    if (!existsSync(dir)) continue
    for (const entry of readdirSync(dir, { withFileTypes: true })) {
      if (!entry.isFile() || !isElf(join(dir, entry.name))) continue
      const needs = maxGlibc(join(dir, entry.name))
      if (needs && compareVersions(needs, MAX_GLIBC) > 0) {
        throw new Error(`${entry.name} needs glibc ${needs}, and the oldest supported system has ${MAX_GLIBC}`)
      }
    }
  }
}

/**
 * Fails unless the C++ runtime that `name`.exe and the libraries beside it need is beside it too. The
 * rescue program must need none.
 */
function checkRuntime(unpacked, name) {
  const runtime = (file) => importedDlls(join(unpacked, file)).filter((dll) => /^(vcruntime|msvcp|concrt|vcomp|vccorlib)\d/i.test(dll))
  const files = readdirSync(unpacked)
  const beside = new Set(files.map((file) => file.toLowerCase()))
  for (const file of [`${name}.exe`, ...files.filter((file) => /\.dll$/i.test(file))]) {
    const missing = runtime(file).find((dll) => !beside.has(dll.toLowerCase()))
    if (missing) throw new Error(`${file} needs ${missing}, which is not beside it`)
  }
  const [extra] = runtime(`${name}-rescue.exe`)
  if (extra) throw new Error(`${name}-rescue.exe must need no library beside it, and needs ${extra}`)
}

/** Does to the programs in `unpacked` what electron-builder does to the ones it makes itself. */
function finishPrograms(unpacked, appConfig, sign) {
  const { builder, dir, pkg, version } = appConfig
  const name = executableName(appConfig, 'win')
  const programs = [`${name}.exe`, `${name}-rescue.exe`].map((file) => join(unpacked, file))
  const icon = buildResource(appConfig, builder.win?.icon ?? builder.icon ?? 'icon.ico')
  if (!icon) throw new Error(`${dir} has no icon.ico for its Windows programs`)
  const companyName = typeof pkg.author === 'string' ? pkg.author : pkg.author?.name
  const resedit = loadResedit(dir)
  for (const exe of programs) brandExe({ exe, icon, version, productName: productName(appConfig), companyName, resedit })
  if (!sign) return
  // The ones in its packages too, such as 7za.exe.
  const all = readdirSync(unpacked, { recursive: true }).filter((file) => file.endsWith('.exe'))
  signFiles(all.map((file) => join(unpacked, file)), builder.win.azureSignOptions)
}

/**
 * Makes the installer and its update file in `out` and returns their paths. For `karui` it wraps
 * `unpacked`, assemble's folder, which also gets its app-update.yml and, for Windows, its programs'
 * icon, version and signature; for `electron`, electron-builder packs the built sources in
 * `appConfig.dir` itself.
 */
export function wrap({ unpacked, appConfig, out, platform, channel, engine, feed, sign }) {
  const windows = platform === 'win'
  if (unpacked) unpacked = realPath(unpacked)
  appConfig = { ...appConfig, dir: realPath(appConfig.dir) }
  const names = publisherNames(appConfig)
  if (sign && !appConfig.builder.win?.azureSignOptions) throw new Error('electron-builder.yml has no win.azureSignOptions to sign with')
  // Without it an installed app would take an update that anybody signed.
  if (sign && !names.length) throw new Error('the name on the certificate is not known: set WIN_PUBLISHER_NAME')
  if (engine === 'karui') {
    if (windows) {
      checkRuntime(unpacked, executableName(appConfig, 'win'))
      finishPrograms(unpacked, appConfig, sign)
    } else {
      checkGlibc(unpacked)
    }
  }
  // Outside `out`: it gets a copy of the config, with the signing certificate's name in it.
  const work = workFolder()
  try {
    const config = join(work, 'electron-builder.json')
    const output = join(work, 'output')
    const include = windows ? join(work, 'installer.nsh') : undefined
    if (include) writeFileSync(include, installerInclude(appConfig))
    const options = builderConfig({ appConfig, channel, feed, output, include, sign, publisher: names[0] })
    writeFileSync(config, JSON.stringify(options), { mode: 0o600 })
    if (windows && engine === 'karui') writeFileSync(join(unpacked, 'resources/app-update.yml'), dump(updateConfig(appConfig, options)))
    const args = [...(windows ? ['--win', 'nsis'] : ['--linux', 'AppImage']), '--x64', '--config', config, '--publish', 'never']
    if (engine === 'karui') args.push('--prepackaged', unpacked)
    // `--publish never` is enough; without tokens a mistake couldn't upload anything either.
    // A certificate in the last two would be used beside Azure's.
    const { GH_TOKEN, GITHUB_TOKEN, WIN_CSC_LINK, CSC_LINK, ...env } = sign ? process.env : withoutSecrets()
    if (sign) {
      const { publisherName, ...azure } = appConfig.builder.win.azureSignOptions
      env[OPTIONS_ENV] = JSON.stringify(azure)
    }
    const run = spawnSync(process.execPath, [join(appConfig.dir, 'node_modules/electron-builder/cli.js'), ...args], {
      cwd: appConfig.dir,
      env,
      encoding: 'utf8',
      maxBuffer: 1 << 28,
      // Its output can have the publisher's name in it.
      stdio: ['ignore', ...(windows ? ['pipe', 'pipe'] : ['inherit', 'inherit'])]
    })
    if (windows) {
      process.stdout.write(withoutPublisher(run.stdout ?? '', names))
      process.stderr.write(withoutPublisher(run.stderr ?? '', names))
    }
    if (run.status !== 0) throw new Error(`electron-builder failed (${run.status ?? run.signal ?? run.error?.message})`)

    const suffix = channel === 'latest' ? '' : `-${channel}`
    const base = `${appConfig.pkg.name}${suffix}-${appConfig.version}`
    const artifacts = windows
      ? [`${base}-setup.exe`, `${base}-setup.exe.blockmap`, `${channel}.yml`]
      : [`${base}.AppImage`, `${channel}-linux.yml`]
    mkdirSync(out, { recursive: true })
    return artifacts.map((name) => {
      if (!existsSync(join(output, name))) throw new Error(`electron-builder made no ${name}`)
      cpSync(join(output, name), join(out, name))
      return join(out, name)
    })
  } finally {
    rmSync(work, { recursive: true, force: true })
  }
}
