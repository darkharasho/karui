// Turns an app into its installer and update file with the app's own electron-builder, so that app
// id, desktop entry, icons and update files are the ones its releases have today.
import { spawnSync } from 'node:child_process'
import { cpSync, existsSync, mkdirSync, mkdtempSync, readdirSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { compareVersions, isElf, maxGlibc } from './glibc.mjs'

/** Ubuntu 22.04's, the oldest supported system's. */
const MAX_GLIBC = '2.35'
export const CHANNELS = ['latest', 'karui', 'electron']

/** Fails for what a later task adds, before anything is built. */
export function checkSupported({ platform, sign }) {
  if (platform === 'win') throw new Error('--platform win is not built yet')
  if (sign) throw new Error('--sign is not built yet')
}

/** The app's electron-builder config with only the names, version, feed and output replaced. */
export function builderConfig({ appConfig: { builder, version }, channel, feed, output }) {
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
    nsis: { ...builder.nsis, artifactName: `\${name}${suffix}-\${version}-setup.\${ext}` }
  }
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
 * Makes the installer and its update file in `out` and returns their paths. For `karui` it wraps
 * `unpacked`, assemble's folder, which also gets its app-update.yml; for `electron`,
 * electron-builder packs the built sources in `appConfig.dir` itself.
 */
export function wrap({ unpacked, appConfig, out, platform, channel, engine, feed, sign }) {
  checkSupported({ platform, sign })
  if (engine === 'karui') checkGlibc(unpacked)
  // Outside `out`: it gets a copy of the config, with the signing certificate's name in it.
  const work = mkdtempSync(join(tmpdir(), 'karui-pack-'))
  try {
    const config = join(work, 'electron-builder.json')
    const output = join(work, 'output')
    writeFileSync(config, JSON.stringify(builderConfig({ appConfig, channel, feed, output })), { mode: 0o600 })
    const args = ['--linux', 'AppImage', '--x64', '--config', config, '--publish', 'never']
    if (engine === 'karui') args.push('--prepackaged', unpacked)
    // `--publish never` is enough; without tokens a mistake couldn't upload anything either.
    const { GH_TOKEN, GITHUB_TOKEN, ...env } = process.env
    const run = spawnSync(process.execPath, [join(appConfig.dir, 'node_modules/electron-builder/cli.js'), ...args], {
      cwd: appConfig.dir,
      env,
      stdio: 'inherit'
    })
    if (run.status !== 0) throw new Error(`electron-builder failed (${run.status ?? run.signal ?? run.error?.message})`)

    const suffix = channel === 'latest' ? '' : `-${channel}`
    const artifacts = [`${appConfig.pkg.name}${suffix}-${appConfig.version}.AppImage`, `${channel}-linux.yml`]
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
