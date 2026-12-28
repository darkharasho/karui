import { spawnSync } from 'node:child_process'
import { cpSync, existsSync, readFileSync, readdirSync, rmSync, symlinkSync, writeFileSync } from 'node:fs'
import { createRequire } from 'node:module'
import { basename, join } from 'node:path'
import { load } from 'js-yaml'
import { describe, expect, it, onTestFinished, vi } from 'vitest'
import { readAppConfig } from '../src/app-config.mjs'
import { assemble } from '../src/assemble.mjs'
import { buildApp } from '../src/build-app.mjs'
import { publisherNames, withoutPublisher } from '../src/sign-win.mjs'
import { builderConfig, installerInclude, updateConfig, wrap } from '../src/wrap.mjs'
import { loadResedit } from '../src/brand-win.mjs'
import { fixtureApp, fixtureHost, fixtureHostWin, tempDir, write } from './fixture-app.mjs'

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

/** The same on Windows. */
function windowsIt(name, fn) {
  it.runIf(process.platform === 'win32')(name, { timeout: 600_000 }, () => {
    if (!HML_DIR) {
      if (process.env.KARUI_REQUIRE_HML === '1') throw new Error('needs HML_DIR (KARUI_REQUIRE_HML=1)')
      console.log('SKIPPED: HML_DIR not set')
      return
    }
    fn()
  })
}

/** What an NSIS installer would install: the 7-Zip archive in it, which 7za finds by itself. */
function unpackInstaller(installer) {
  const { path7za } = createRequire(join(HML_DIR, 'package.json'))('7zip-bin')
  const dir = tempDir('installed')
  const run = spawnSync(path7za, ['x', installer, `-o${dir}`, '-y'], { encoding: 'utf8' })
  // 1: it warns about what is before and after the archive.
  expect(run.status, run.stderr).toBeLessThan(2)
  return dir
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

  it.each([
    [{ libraries: ['MSVCP140.dll', 'VCRUNTIME140.dll'] }, /^hml\.exe needs MSVCP140\.dll, which is not beside it$/],
    [{ runtime: ['VCRUNTIME140_1.dll'] }, /^vcruntime140\.dll needs VCRUNTIME140_1\.dll, which is not beside it$/],
    // It is there to help when the host's own files are the problem.
    [{ rescue: ['VCRUNTIME140.dll'] }, /^hml-rescue\.exe must need no library beside it, and needs VCRUNTIME140\.dll$/]
  ])('refuses a Windows host whose C++ runtime is missing: %j', (host, message) => {
    const app = fixtureApp()
    const appConfig = readAppConfig(app)
    const unpacked = assemble({ built: app, hostDir: fixtureHostWin(host), appConfig, out: join(tempDir('out'), 'unpacked'), platform: 'win' })
    expect(() => wrap({ unpacked, appConfig, out: tempDir('artifacts'), platform: 'win', channel: 'karui', engine: 'karui' })).toThrow(message)
  })

  it('refuses to sign without an account or the name on its certificate', () => {
    const appConfig = readAppConfig(fixtureApp())
    const sign = () => wrap({ appConfig, out: tempDir('artifacts'), platform: 'win', channel: 'electron', engine: 'electron', sign: true })
    expect(sign).toThrow(/no win\.azureSignOptions/)
    appConfig.builder.win.azureSignOptions = { endpoint: 'https://example.net/' }
    vi.stubEnv('WIN_PUBLISHER_NAME', '')
    onTestFinished(() => vi.unstubAllEnvs())
    expect(sign).toThrow(/set WIN_PUBLISHER_NAME/)
  })

  windowsIt('makes an installer with the names, icon and version of the app', () => {
    const app = fixtureApp()
    cpSync(join(HML_DIR, 'build'), join(app, 'build'), { recursive: true })
    const appConfig = readAppConfig(app, { version: '1.2.3' })
    const unpacked = assemble({ built: app, hostDir: fixtureHostWin(), appConfig, out: join(tempDir('out'), 'unpacked'), platform: 'win' })
    rmSync(join(app, 'node_modules'), { recursive: true })
    symlinkSync(join(HML_DIR, 'node_modules'), join(app, 'node_modules'), 'junction')
    const artifacts = wrapped({ platform: 'win', channel: 'karui' }, { appConfig, unpacked })
    expect(names(artifacts)).toEqual(['hml-karui-1.2.3-setup.exe', 'hml-karui-1.2.3-setup.exe.blockmap', 'karui.yml'])
    expect(yaml(artifacts.find((file) => file.endsWith('.yml')))).toMatchObject({ version: '1.2.3', path: 'hml-karui-1.2.3-setup.exe' })

    const installed = unpackInstaller(artifacts.find((file) => file.endsWith('.exe')))
    expect(readdirSync(installed).sort()).toEqual(['hml-rescue.exe', 'hml.exe', 'resources', 'vcruntime140.dll'])
    expect(yaml(join(installed, 'resources/app-update.yml'))).toEqual({
      provider: 'github', owner: 'someone', repo: 'hml', releaseType: 'draft', channel: 'karui', updaterCacheDirName: 'hml-updater'
    })
    const { NtExecutable, NtExecutableResource, Resource } = loadResedit(HML_DIR)
    for (const name of ['hml.exe', 'hml-rescue.exe']) {
      const { entries } = NtExecutableResource.from(NtExecutable.from(readFileSync(join(installed, name))))
      const strings = Resource.VersionInfo.fromEntries(entries)[0].getStringValues({ lang: 1033, codepage: 1200 })
      expect(strings).toMatchObject({ ProductName: 'HML', FileVersion: '1.2.3', CompanyName: 'someone' })
      expect(Resource.IconGroupEntry.fromEntries(entries)).toHaveLength(1)
    }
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

  describe('for Windows', () => {
    const signed = () => {
      const app = appConfig()
      app.builder.win.azureSignOptions = { publisherName: 'Some Person', endpoint: 'https://example.net/' }
      return app
    }
    const config = (options, app = signed()) => builderConfig({ appConfig: app, channel: 'latest', output: '/out', include: '/work/installer.nsh', ...options })

    it('signs with signFiles, and keeps the publisher for the updater', () => {
      const { win, nsis } = config({ sign: true, publisher: 'Another Person' })
      expect(win).toEqual({
        executableName: 'hml',
        forceCodeSigning: true,
        signtoolOptions: { sign: expect.stringMatching(/sign-win\.mjs$/), signingHashAlgorithms: ['sha256'], publisherName: 'Another Person' }
      })
      expect(nsis.include).toBe('/work/installer.nsh')
    })

    it('has no publisher in an unsigned build, which could not update', () => {
      expect(config().win).toEqual({ executableName: 'hml', signExecutable: false })
    })
  })
})

describe('updateConfig', () => {
  it('is what electron-builder writes into its own Windows builds', () => {
    const appConfig = readAppConfig(fixtureApp())
    const config = (options) => builderConfig({ appConfig, channel: 'karui', output: '/out', include: '/i.nsh', ...options })
    const github = { provider: 'github', owner: 'someone', repo: 'hml', releaseType: 'draft', channel: 'karui', updaterCacheDirName: 'hml-updater' }
    expect(updateConfig(appConfig, config())).toEqual(github)
    // The updater only installs what this publisher signed.
    expect(updateConfig(appConfig, config({ sign: true, publisher: 'Some Person' }))).toEqual({ ...github, publisherName: ['Some Person'] })
  })
})

describe('installerInclude', () => {
  it('has the app\'s own include and KarUI\'s check', () => {
    const app = fixtureApp()
    const appConfig = readAppConfig(app)
    const ours = /^\ufeff!include "[^"]*installer\.nsh"\n$/
    expect(installerInclude(appConfig)).toMatch(ours)
    // electron-builder's default name.
    write(join(app, 'build/installer.nsh'), '')
    expect(installerInclude(appConfig)).toContain(`!include "${join(app, 'build/installer.nsh')}"\n`)
    appConfig.builder.nsis.include = 'nsis/own.nsh'
    expect(() => installerInclude(appConfig)).toThrow(/nsis\/own\.nsh/)
    write(join(app, 'nsis/own.nsh'), '')
    expect(installerInclude(appConfig)).toContain(`!include "${join(app, 'nsis/own.nsh')}"\n`)
  })
})

describe('publisherNames', () => {
  const appConfig = { builder: { win: { azureSignOptions: { publisherName: 'From Config' } } } }

  it('takes WIN_PUBLISHER_NAME before the app\'s config', () => {
    expect(publisherNames(appConfig, { WIN_PUBLISHER_NAME: 'From Environment' })).toEqual(['From Environment', 'From Config'])
    expect(publisherNames(appConfig, { WIN_PUBLISHER_NAME: '' })).toEqual(['From Config'])
    expect(publisherNames({ builder: {} }, {})).toEqual([])
  })
})

describe('withoutPublisher', () => {
  it('leaves no form of the name in what is printed', () => {
    const text = 'signing {"publisherName":"Zo\u00eb \\"Z\\" Person"}\nIssued to: Zo\u00eb "Z" Person\nCN=ZO\u00cb "Z" PERSON, C=US\nbuilding'
    expect(withoutPublisher(text, ['Zo\u00eb "Z" Person'])).toBe('signing {"publisherName":"<publisher>"}\nIssued to: <publisher>\nCN=<publisher>, C=US\nbuilding')
  })
})
