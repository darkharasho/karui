import { copyFileSync, existsSync, readFileSync, readdirSync, rmSync, statSync } from 'node:fs'
import { join } from 'node:path'
import { describe, expect, it } from 'vitest'
import { productName, readAppConfig } from '../src/app-config.mjs'
import { assemble } from '../src/assemble.mjs'
import { fixtureApp, fixtureHost, fixtureHostWin, LICENCES, tempDir, XKB } from './fixture-app.mjs'

/** The fixture app assembled, for Linux unless `platform` says otherwise. */
function assembled({ app = fixtureApp(), hostDir = fixtureHost(), version, platform = 'linux' } = {}) {
  const out = join(tempDir('out'), 'unpacked')
  const dir = assemble({
    built: app,
    hostDir,
    appConfig: readAppConfig(app, { version }),
    out,
    platform
  })
  expect(dir).toBe(out)
  return dir
}
const json = (file) => JSON.parse(readFileSync(file, 'utf8'))
// Windows keeps no such bit.
const executable = (file) => process.platform === 'win32' || (statSync(file).mode & 0o111) !== 0

describe('assemble', () => {
  it('lays the app out as the spec says', () => {
    const dir = assembled()
    expect(readdirSync(dir).sort()).toEqual([LICENCES, 'hml', 'hml-host', 'lib', 'resources'])
    expect(readdirSync(join(dir, 'lib'))).toEqual(['libextra.so.1', ...XKB])
    expect(readdirSync(join(dir, 'resources')).sort()).toEqual(['app', 'ecosystem-snapshot.json', 'karui-app.json'])
    // The app's own resources folder is in it too: HML's main process loads its icon from there.
    expect(readdirSync(join(dir, 'resources/app')).sort()).toEqual(['LICENSE', 'node_modules', 'out', 'package.json', 'resources'])
    expect(readFileSync(join(dir, 'resources/app/LICENSE'), 'utf8')).toBe('the licence')
    expect(readdirSync(join(dir, 'resources/app/resources'))).toEqual(['icon.png'])
    expect(readFileSync(join(dir, 'resources/app/out/renderer/index.html'), 'utf8')).toBe('renderer')
  })

  it('has the rescue program start the host on Linux, and the host start it on Windows', () => {
    const hostDir = fixtureHost()
    const same = (a, b) => readFileSync(a).equals(readFileSync(b))
    const linux = assembled({ hostDir })
    for (const [from, to] of [['karui-rescue', 'hml'], ['karui', 'hml-host']]) {
      expect(same(join(hostDir, from), join(linux, to))).toBe(true)
      expect(executable(join(linux, to))).toBe(true)
    }
    const winHost = fixtureHostWin()
    const win = assembled({ hostDir: winHost, platform: 'win' })
    // With the C++ runtime the host needs.
    expect(readdirSync(win).sort()).toEqual([LICENCES, 'hml-rescue.exe', 'hml.exe', 'resources', 'vcruntime140.dll'])
    expect(same(join(winHost, 'karui.exe'), join(win, 'hml.exe'))).toBe(true)
    expect(same(join(winHost, 'karui-rescue.exe'), join(win, 'hml-rescue.exe'))).toBe(true)
  })

  it.each(['linux', 'win'])('has the licences of what is in the host on %s, and refuses a host without them', (platform) => {
    const hostDir = platform === 'win' ? fixtureHostWin() : fixtureHost()
    expect(readFileSync(join(assembled({ hostDir, platform }), LICENCES), 'utf8')).toBe('the licences')
    rmSync(join(hostDir, LICENCES))
    expect(() => assembled({ hostDir, platform })).toThrow(/has no THIRD-PARTY-LICENSES\.txt, .*build-host-/)
  })

  it('ships production dependencies only', () => {
    const modules = join(assembled(), 'resources/app/node_modules')
    expect(readdirSync(modules).sort()).toEqual(['7zip-bin', 'deep', 'zustand'])
    expect(json(join(modules, 'zustand/node_modules/shared/package.json')).version).toBe('2.0.0')
    expect(existsSync(join(modules, 'zustand/index.js'))).toBe(true)
    expect(existsSync(join(modules, 'zustand/README.md'))).toBe(false)
    expect(existsSync(join(modules, '7zip-bin/win/x64/7za.exe'))).toBe(false)
  })

  it('refuses an app whose dependency is not installed', () => {
    const app = fixtureApp({ packageJson: { dependencies: { gone: '^1.0.0' } } })
    expect(() => assembled({ app })).toThrow(/gone.*not installed/)
  })

  it('keeps 7za executable', () => {
    expect(executable(join(assembled(), 'resources/app/node_modules/7zip-bin/linux/x64/7za'))).toBe(true)
  })

  it('refuses a Linux host without its XKB libraries', () => {
    for (const missing of XKB) {
      const hostDir = fixtureHost(XKB.filter((name) => name !== missing))
      expect(() => assembled({ hostDir })).toThrow(`has no ${missing}, which`)
    }
    expect(() => assembled({ hostDir: fixtureHost([]) })).toThrow(/has no libxkbcommon\.so\.0, .*build-host-linux\.sh/)
    const hostDir = fixtureHost()
    rmSync(join(hostDir, 'lib'), { recursive: true })
    expect(() => assembled({ hostDir })).toThrow(/has no libxkbcommon\.so\.0, /)
  })

  it('refuses a package.json with a productName', () => {
    const app = fixtureApp({ packageJson: { productName: 'HML' } })
    expect(() => assembled({ app })).toThrow(/productName/)
  })

  it('tells the host the name electron-builder shows for the app', () => {
    const dir = assembled()
    expect(json(join(dir, 'resources/karui-app.json'))).toEqual({ name: 'HML' })
    // The data folder is named after this one.
    expect(json(join(dir, 'resources/app/package.json'))).not.toHaveProperty('productName')
    const name = (builder, pkg) => productName({ builder, pkg: { name: 'pkg', ...pkg } })
    expect(name({ productName: 'Built' }, { productName: 'Manifest' })).toBe('Built')
    expect(name({}, { productName: 'Manifest' })).toBe('Manifest')
    expect(name({}, {})).toBe('pkg')
  })

  it('gives the app its version, and no scripts or devDependencies', () => {
    expect(json(join(assembled(), 'resources/app/package.json')).version).toBe('1.2.3')
    const pkg = json(join(assembled({ version: '9.8.7' }), 'resources/app/package.json'))
    expect(pkg).toMatchObject({ name: 'hml', version: '9.8.7', main: './out/main/index.js' })
    expect(pkg).not.toHaveProperty('scripts')
    expect(pkg).not.toHaveProperty('devDependencies')
  })
})
