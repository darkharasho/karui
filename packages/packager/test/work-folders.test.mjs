// A temporary folder can have two names: TEMP on GitHub's Windows has a short one in it (RUNNER~1),
// and TMPDIR can be a link. Vite finds the real name of its root by itself, and fails if it was given
// files by the other, so the packager must give no tool anything but the real one.
import { spawnSync } from 'node:child_process'
import { readFileSync, readdirSync, realpathSync, symlinkSync } from 'node:fs'
import { basename, join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { describe, expect, it } from 'vitest'
import { fixtureApp, fixtureHost, fixtureHostWin, shortPath, tempDir, write } from './fixture-app.mjs'
import { HML_DIR, hmlIt } from './hml.mjs'

const cli = resolve(fileURLToPath(import.meta.url), '../../src/cli.mjs')
const windows = process.platform === 'win32'

/** A folder by a second name, which is a link's. */
function linked() {
  const link = join(tempDir('links'), 'link')
  symlinkSync(realpathSync.native(tempDir('Temporary folder')), link, 'junction')
  return link
}

function shortNamed() {
  const short = shortPath(realpathSync.native(tempDir('Temporary folder')))
  expect(basename(short), 'this drive has no short names').toContain('~')
  return short
}

/** Runs karui-pack with its work in `temp`. */
function pack(temp, options) {
  const all = { platform: windows ? 'win' : 'linux', host: windows ? fixtureHostWin() : fixtureHost(), channel: 'karui', ...options }
  const env = { ...process.env, TMPDIR: temp, TEMP: temp, TMP: temp }
  return spawnSync(process.execPath, [cli, ...Object.entries(all).flatMap(([name, value]) => [`--${name}`, value])], { env, encoding: 'utf8', maxBuffer: 1 << 28 })
}

// Writes down every path it was given, and makes what the program it stands for would have.
const RECORD = `#!/usr/bin/env node
const { appendFileSync, mkdirSync, readFileSync, writeFileSync } = require('node:fs')
const option = (name) => process.argv[process.argv.indexOf(name) + 1]
let paths = [process.cwd(), process.argv[1]]
if (process.argv.includes('--outDir')) {
  paths.push(option('--outDir'))
  mkdirSync(option('--outDir'), { recursive: true })
} else {
  const { directories, nsis } = JSON.parse(readFileSync(option('--config'), 'utf8'))
  paths.push(option('--config'), directories.output, ...(nsis.include ? [nsis.include] : []))
  mkdirSync(directories.output, { recursive: true })
  for (const name of ['hml-karui-1.2.3-setup.exe', 'hml-karui-1.2.3-setup.exe.blockmap', 'karui.yml', 'hml-karui-1.2.3.AppImage', 'karui-linux.yml']) {
    writeFileSync(directories.output + '/' + name, '')
  }
}
appendFileSync(process.env.RECORD_TO, paths.map((path) => JSON.stringify(path) + '\\n').join(''))
`

/** karui-pack gives the build tools no path below `temp`, the other name of a folder. */
function checkPaths(temp) {
  const app = fixtureApp()
  write(join(app, 'node_modules/electron-vite/bin/electron-vite.js'), RECORD)
  write(join(app, 'node_modules/electron-builder/cli.js'), RECORD)
  expect(spawnSync('git', ['init', '-q', app]).status).toBe(0)
  const record = join(tempDir('record'), 'paths')
  process.env.RECORD_TO = record
  const { status, stderr } = pack(temp, { app, engine: 'electron', out: tempDir('out') })
  delete process.env.RECORD_TO
  expect(status, stderr).toBe(0)
  const paths = readFileSync(record, 'utf8').trim().split('\n').map((line) => JSON.parse(line))
  const real = realpathSync.native(temp)
  expect(paths.length).toBeGreaterThan(5)
  expect(paths.filter((path) => !resolve(path).startsWith(real))).toEqual([])
}

describe('a temporary folder with two names', () => {
  it('is used by its real one when it is a link', () => checkPaths(linked()))

  it.runIf(windows)('is used by its real one when it has a short one', () => checkPaths(shortNamed()))

  // The real builds, with a stand-in for the host.
  hmlIt().each(['electron', 'karui'])('makes HML\'s package for %s', { timeout: 600_000 }, (engine) => {
    const out = tempDir('out')
    const { status, stdout, stderr } = pack(windows ? shortNamed() : linked(), { app: HML_DIR, engine, out, version: '9.8.7' })
    expect(status, (stdout + stderr).slice(-3000)).toBe(0)
    expect(readdirSync(out).sort()).toEqual(windows ? ['hml-karui-9.8.7-setup.exe', 'hml-karui-9.8.7-setup.exe.blockmap', 'karui.yml'] : ['hml-karui-9.8.7.AppImage', 'karui-linux.yml'])
  })

  // By another name of it `out` would not look like a part of the checkout.
  it('does not hide that the output is inside the checkout', () => {
    const app = fixtureApp()
    const link = join(tempDir('links'), 'app')
    symlinkSync(app, link, 'junction')
    expect(spawnSync('git', ['init', '-q', app]).status).toBe(0)
    const { status, stderr } = pack(tempDir('temp'), { app, engine: 'karui', out: join(link, 'dist') })
    expect({ status, stderr }).toEqual({ status: 2, stderr: expect.stringContaining('read-only') })
  })
})
