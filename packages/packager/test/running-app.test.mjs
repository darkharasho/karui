// installer.nsh's check for a running app, compiled alone into a program that installs nothing. The
// app is this Node under the app's name, in a folder of the test's own.
import { spawn, spawnSync } from 'node:child_process'
import { copyFileSync, mkdirSync, symlinkSync } from 'node:fs'
import { createRequire } from 'node:module'
import { join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { afterEach, beforeAll, describe, expect, it } from 'vitest'
import { tempDir } from './fixture-app.mjs'

const HML_DIR = process.env.HML_DIR
const runs = HML_DIR && process.platform === 'win32'
if (!runs) {
  if (process.env.KARUI_REQUIRE_HML === '1' && process.platform === 'win32') throw new Error('needs HML_DIR (KARUI_REQUIRE_HML=1)')
  console.log('SKIPPED: HML_DIR not set, or not Windows')
}
const here = fileURLToPath(new URL('.', import.meta.url))
const CLOSING_MS = 4000
const STAYS = 'setInterval(() => {}, 1000)'
const closesAfter = (ms) => `setTimeout(() => {}, ${ms})`

describe.skipIf(!runs)('the installer\'s check for a running app', { timeout: 60_000 }, () => {
  let checker
  const started = []

  beforeAll(async () => {
    const { getMakeNsisPath } = createRequire(join(HML_DIR, 'package.json'))('app-builder-lib/out/toolsets/windows')
    const nsis = await getMakeNsisPath()
    checker = join(tempDir('nsis'), 'running-app.exe')
    const plugins = join(nsis.env.NSISDIR, 'Plugins', 'x86-unicode')
    const include = resolve(here, '../src/installer.nsh')
    const defines = { OUT: checker, PLUGINS: plugins, INCLUDE: include, KARUI_CLOSING_MS: CLOSING_MS }
    const args = Object.entries(defines).map(([name, value]) => `-D${name}=${value}`)
    const run = spawnSync(nsis.path, ['-WX', '-INPUTCHARSET', 'UTF8', ...args, join(here, 'fixtures/running-app.nsi')], {
      env: { ...process.env, ...nsis.env },
      encoding: 'utf8'
    })
    expect(run.status, run.stdout + run.stderr).toBe(0)
  }, 300_000)
  afterEach(() => started.splice(0).forEach((app) => app.kill()))

  /** An install folder with a program in it. */
  function folder(name = 'hml') {
    const dir = join(tempDir('installed'), name)
    mkdirSync(dir)
    copyFileSync(process.execPath, join(dir, 'hml.exe'))
    return dir
  }

  async function start(dir, code) {
    const app = spawn(join(dir, 'hml.exe'), ['-e', `console.log('up'); ${code}`], { stdio: ['ignore', 'pipe', 'inherit'] })
    started.push(app)
    app.ended = new Promise((done) => app.on('exit', done))
    await new Promise((up) => app.stdout.once('data', up))
    return app
  }

  const isRunning = (app) => app.exitCode === null && app.signalCode === null

  async function check(dir, ...args) {
    const from = Date.now()
    // NSIS takes the rest of the line as the folder, without quotes.
    const run = spawn(checker, [...args, `/D=${dir}`], { windowsVerbatimArguments: true, stdio: 'ignore' })
    const status = await new Promise((done) => run.on('exit', done))
    return { status, ms: Date.now() - from }
  }

  it('goes on at once when nothing runs', async () => {
    const { status, ms } = await check(folder(), '--updated')
    expect(status).toBe(0)
    expect(ms).toBeLessThan(CLOSING_MS)
  })

  it('goes on when the folder does not exist', async () => {
    expect(await check(join(tempDir('installed'), 'none'))).toMatchObject({ status: 0 })
  })

  it('waits for one app that is closing', async () => {
    const dir = folder()
    const app = await start(dir, closesAfter(2000))
    const { status } = await check(dir, '--updated')
    expect(status).toBe(0)
    // By itself, not ended.
    expect(app.exitCode).toBe(0)
  })

  it.each(['hml', "It's a 'test' folder", 'Jos\u00e9 \u00dcn\u0131 \u65e5\u672c', '$(x) %TEMP% & {a}'])(
    'ends an app that does not close, in "%s"',
    async (name) => {
      const dir = folder(name)
      const apps = [await start(dir, STAYS), await start(dir, STAYS)]
      const { status, ms } = await check(dir, '--updated')
      expect(status).toBe(0)
      expect(ms).toBeGreaterThanOrEqual(CLOSING_MS)
      expect(apps.map(isRunning)).toEqual([false, false])
    }
  )

  it('finds the app whatever the case of the folder, and through a link', async () => {
    const dir = folder()
    const app = await start(dir, STAYS)
    expect(await check(dir.toUpperCase(), '--updated')).toMatchObject({ status: 0 })
    expect(isRunning(app)).toBe(false)
    const link = join(tempDir('link'), 'link')
    symlinkSync(dir, link, 'junction')
    const other = await start(dir, STAYS)
    expect(await check(link, '--updated')).toMatchObject({ status: 0 })
    expect(isRunning(other)).toBe(false)
  })

  it('leaves programs in other folders alone', async () => {
    const dir = folder()
    const [beside, below] = [folder('hml'), `${dir}-2`]
    mkdirSync(below)
    copyFileSync(process.execPath, join(below, 'hml.exe'))
    const apps = [await start(beside, STAYS), await start(below, STAYS)]
    const { status, ms } = await check(dir, '--updated')
    expect(status).toBe(0)
    expect(ms).toBeLessThan(CLOSING_MS)
    expect(apps.map(isRunning)).toEqual([true, true])
  })

  it('stops when the app is started again and again', async () => {
    const dir = folder()
    let stop = false
    const again = async () => {
      while (!stop) await (await start(dir, STAYS)).ended
    }
    const loop = again()
    await new Promise((done) => setTimeout(done, 500))
    const { status } = await check(dir, '--updated')
    stop = true
    started.forEach((app) => app.kill())
    await loop
    expect(status).toBe(2)
  })

  it('also ends an app that runs while an installer is started by hand', async () => {
    const dir = folder()
    const app = await start(dir, STAYS)
    expect(await check(dir)).toMatchObject({ status: 0 })
    expect(isRunning(app)).toBe(false)
  })
})
