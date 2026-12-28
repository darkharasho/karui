import { spawnSync } from 'node:child_process'
import { existsSync, readFileSync, readdirSync, rmSync, symlinkSync, writeFileSync } from 'node:fs'
import { createRequire } from 'node:module'
import { basename, join } from 'node:path'
import { load } from 'js-yaml'
import { describe, expect, it } from 'vitest'
import { readAppConfig } from '../src/app-config.mjs'
import { assemble } from '../src/assemble.mjs'
import { buildApp } from '../src/build-app.mjs'
import { builderConfig, wrap } from '../src/wrap.mjs'
import { fixtureApp, fixtureHost, tempDir } from './fixture-app.mjs'

const HML_DIR = process.env.HML_DIR

/** A test that wraps with HML's electron-builder: it skips without HML_DIR on Linux. */
function builderIt(name, fn) {
  it(name, { timeout: 300_000 }, () => {
    if (!HML_DIR || process.platform !== 'linux') {
      if (process.env.KARUI_REQUIRE_HML === '1') throw new Error('needs HML_DIR and Linux (KARUI_REQUIRE_HML=1)')
      console.log('SKIPPED: HML_DIR not set, or not Linux')
      return
    }
    fn()
  })
}

/** The fixture app, assembled, with HML's node_modules (so its electron-builder) in its sources. */
function assembledApp(version = '1.2.3') {
  const app = fixtureApp()
  const appConfig = readAppConfig(app, { version })
  const unpacked = assemble({ built: app, hostDir: fixtureHost(), appConfig, out: join(tempDir('out'), 'unpacked'), platform: 'linux' })
  rmSync(join(app, 'node_modules'), { recursive: true })
  symlinkSync(join(HML_DIR, 'node_modules'), join(app, 'node_modules'))
  return { appConfig, unpacked }
}

function wrapped(options, { appConfig, unpacked } = assembledApp()) {
  const out = tempDir('artifacts')
  const artifacts = wrap({ unpacked, appConfig, out, platform: 'linux', channel: 'latest', engine: 'karui', ...options })
  expect(artifacts.map((file) => basename(file)).sort()).toEqual(readdirSync(out).sort())
  return artifacts
}

function extract(appImage) {
  const dir = tempDir('extracted')
  const run = spawnSync(appImage, ['--appimage-extract'], { cwd: dir, encoding: 'utf8' })
  expect(run.status, run.stderr).toBe(0)
  return join(dir, 'squashfs-root')
}
const yaml = (file) => load(readFileSync(file, 'utf8'))
const names = (artifacts) => artifacts.map((file) => basename(file)).sort()

describe('wrap', () => {
  builderIt('writes the channel into app-update.yml', () => {
    const update = (channel) => {
      const appImage = wrapped({ channel }).find((file) => file.endsWith('.AppImage'))
      return yaml(join(extract(appImage), 'resources/app-update.yml'))
    }
    const github = { provider: 'github', owner: 'someone', repo: 'hml', releaseType: 'draft', updaterCacheDirName: 'hml-updater' }
    expect(update('latest')).toEqual(github)
    expect(update('karui')).toEqual({ ...github, channel: 'karui' })
  })

  builderIt('names the files per engine', () => {
    expect(names(wrapped({ channel: 'latest' }))).toEqual(['hml-1.2.3.AppImage', 'latest-linux.yml'])
    expect(names(wrapped({ channel: 'karui' }))).toEqual(['hml-karui-1.2.3.AppImage', 'karui-linux.yml'])
    const artifacts = wrapped({ channel: 'electron' })
    expect(names(artifacts)).toEqual(['electron-linux.yml', 'hml-electron-1.2.3.AppImage'])
    expect(yaml(artifacts.find((file) => file.endsWith('.yml')))).toMatchObject({
      version: '1.2.3',
      path: 'hml-electron-1.2.3.AppImage'
    })
  })

  // A prerelease version would otherwise pick its own channel ("beta").
  builderIt('keeps the channel whatever the version', () => {
    const artifacts = wrapped({ channel: 'latest' }, assembledApp('1.3.0-beta.1'))
    expect(names(artifacts)).toEqual(['hml-1.3.0-beta.1.AppImage', 'latest-linux.yml'])
  })

  builderIt('--feed replaces the publish config', () => {
    const appImage = wrapped({ channel: 'karui', feed: 'http://127.0.0.1:8123/feed' }).find((file) => file.endsWith('.AppImage'))
    expect(yaml(join(extract(appImage), 'resources/app-update.yml'))).toEqual({
      provider: 'generic',
      url: 'http://127.0.0.1:8123/feed',
      channel: 'karui',
      updaterCacheDirName: 'hml-updater'
    })
  })

  // npm, which electron-builder asks what to ship, loses packages when node_modules holds links.
  builderIt('packs the Electron build with all its dependencies', () => {
    const { source } = buildApp({ app: HML_DIR, out: tempDir('built'), engines: ['electron'], forPackaging: true })
    const appConfig = readAppConfig(source, { version: '9.8.7' })
    const appImage = wrapped({ engine: 'electron', channel: 'electron' }, { appConfig }).find((file) => file.endsWith('.AppImage'))
    const asar = createRequire(join(HML_DIR, 'package.json'))('@electron/asar')
    const archive = join(extract(appImage), 'resources/app.asar')
    const files = asar.listPackage(archive)
    for (const name of Object.keys(appConfig.pkg.dependencies)) expect(files).toContain(`/node_modules/${name}/package.json`)
    expect(files).toContain('/LICENSE')
    // Only js-yaml needs it.
    expect(files).toContain('/node_modules/argparse/package.json')
    expect(JSON.parse(asar.extractFile(archive, 'package.json').toString()).version).toBe('9.8.7')
  })

  it('refuses a host that needs a newer glibc than 2.35', () => {
    const app = fixtureApp()
    const hostDir = fixtureHost()
    const elf = readFileSync(join(hostDir, 'karui'))
    elf.write('GLIBC_2.38', elf.indexOf('GLIBC_2.17'), 'latin1')
    writeFileSync(join(hostDir, 'karui'), elf)
    const appConfig = readAppConfig(app)
    const unpacked = assemble({ built: app, hostDir, appConfig, out: join(tempDir('out'), 'unpacked'), platform: 'linux' })
    const out = join(tempDir('artifacts'), 'out')
    expect(() => wrap({ unpacked, appConfig, out, platform: 'linux', channel: 'karui', engine: 'karui' })).toThrow(
      /hml-host needs glibc 2\.38.*2\.35/
    )
    expect(existsSync(out)).toBe(false)
  })

  it('says that Windows and signing are not built yet', () => {
    const appConfig = readAppConfig(fixtureApp())
    const options = { unpacked: '/nonexistent', appConfig, out: tempDir('out'), channel: 'karui', engine: 'karui' }
    expect(() => wrap({ ...options, platform: 'win' })).toThrow(/win.*not built yet/)
    expect(() => wrap({ ...options, platform: 'linux', sign: true })).toThrow(/sign.*not built yet/)
  })
})

describe('builderConfig', () => {
  const appConfig = () => readAppConfig(fixtureApp(), { version: '2.0.0' })

  it.each([
    ['latest', '${name}-${version}.${ext}', '${name}-${version}-setup.${ext}'],
    ['karui', '${name}-karui-${version}.${ext}', '${name}-karui-${version}-setup.${ext}'],
    ['electron', '${name}-electron-${version}.${ext}', '${name}-electron-${version}-setup.${ext}']
  ])('names the %s files on both platforms', (channel, linux, windows) => {
    const config = builderConfig({ appConfig: appConfig(), channel, output: '/out' })
    expect(config.appImage.artifactName).toBe(linux)
    expect(config.nsis.artifactName).toBe(windows)
  })

  it('changes nothing else in the app\'s config', () => {
    const app = appConfig()
    const { publish, appImage, nsis, directories, extraMetadata, detectUpdateChannel, ...rest } = builderConfig({
      appConfig: app,
      channel: 'karui',
      output: '/out'
    })
    const { publish: p, appImage: a, nsis: n, directories: d, ...appRest } = app.builder
    expect(rest).toEqual(appRest)
    expect(directories).toEqual({ buildResources: 'build', output: '/out' })
    expect(extraMetadata).toEqual({ version: '2.0.0' })
    expect(detectUpdateChannel).toBe(false)
  })
})
