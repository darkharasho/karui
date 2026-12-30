// node --test scripts/update-chain/windows.test.mjs
// The parts of windows.mjs that can be tried on a machine that is kept. Nothing here installs
// anything, or writes to the firewall or the certificates, and to the registry only a link scheme of its
// own, which is removed.
import assert from 'node:assert/strict'
import { execFile, execFileSync, spawn, spawnSync } from 'node:child_process'
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { createHash } from 'node:crypto'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { after, before, test } from 'node:test'
import { fileURLToPath } from 'node:url'
import { waitFor } from './lib.mjs'
import { followFeed, hookKarui } from './windows-builds.mjs'
import {
  checkMachine, chooseCases, failureLines, forgetHandler, handlerOf, installRecord, installers, isRunning, keyHash, mainProcesses, openChain, openLink, ownProcesses, placesOf, powershell, processes, protect, signForTest, summary, withoutDebug
} from './windows-session.mjs'

const onWindows = { skip: process.platform !== 'win32' && 'needs Windows' }
const places = placesOf(process.platform === 'win32' ? 'C:\\Users\\someone' : '/home/someone')
let folder
before(() => (folder = mkdtempSync(join(tmpdir(), 'windows-chain-'))))
after(() => rmSync(folder, { recursive: true, force: true }))

test('windows.mjs does nothing without KARUI_DISPOSABLE_WINDOWS=1', () => {
  const { KARUI_DISPOSABLE_WINDOWS, ...env } = process.env
  for (const more of [{}, { KARUI_DISPOSABLE_WINDOWS: '' }, { KARUI_DISPOSABLE_WINDOWS: 'true' }]) {
    const run = spawnSync(process.execPath, [fileURLToPath(new URL('windows.mjs', import.meta.url)), '--host', folder, '--hml', folder], { env: { ...env, ...more }, encoding: 'utf8' })
    assert.equal(run.status, 1)
    assert.match(run.stderr, /^update-chain: this installs and removes HML/)
    assert.equal(run.stdout, '')
  }
})

test('the variable alone is not enough', () => {
  const env = { KARUI_DISPOSABLE_WINDOWS: '1' }
  const none = () => false
  assert.throws(() => checkMachine({ env, platform: 'linux', places, exists: none }), /needs Windows/)
  for (const [name, path] of Object.entries(places)) {
    const check = () => checkMachine({ env, platform: 'win32', places, exists: (file) => file === path })
    if (name === 'home') check()
    else assert.throws(check, /there is an HML here/, name)
  }
})

test('the end says which cases were not run', () => {
  const all = ['quit', 'data', 'signed']
  assert.deepEqual(summary({ all, only: ['quit', 'data'], failed: [] }), ['skipped signed (no --signed)', 'update-chain: 2 of 3 cases ok, 1 not run'])
  assert.deepEqual(summary({ all, only: ['quit'], failed: ['quit'], signed: 'x' }), ['skipped data', 'skipped signed', 'update-chain: 0 of 3 cases ok, 1 failed, 2 not run'])
  assert.deepEqual(summary({ all: ['signed-back'], only: [], failed: [] })[0], 'skipped signed-back (no --signed)')
  assert.deepEqual(summary({ all, only: all, failed: [], signed: 'x' }), ['update-chain: 3 of 3 cases ok'])
})

test('with --signed the cases that need it are run, or nothing is', () => {
  const all = ['quit', 'signed', 'signed-back']
  const [karui, electron] = [join('out', 'karui', 'karui.yml'), join('out', 'electron', 'electron.yml')]
  const choose = (more, files = [karui, electron]) => chooseCases({ all, exists: (file) => files.includes(file), ...more })
  const signed = join('out', 'karui')
  assert.deepEqual(choose({ signed }), all)
  assert.deepEqual(choose({}), ['quit'])
  assert.deepEqual(choose({ signed, only: ['signed-back'] }), ['signed-back'])
  assert.throws(() => choose({ signed }, [karui]), /--signed: there is no .*electron\.yml/)
  assert.throws(() => choose({ signed }, [electron]), /--signed: there is no .*karui\.yml/)
  // Whatever else is asked for.
  assert.throws(() => choose({ signed, only: ['quit'] }, []), /--signed: there is no/)
  // As from a variable that isn't set.
  assert.throws(() => choose({ signed: '' }), /--signed: there is no/)
  for (const name of ['signed', 'signed-back']) assert.throws(() => choose({ only: ['quit', name] }), new RegExp(`the case ${name} needs --signed`))
  assert.throws(() => choose({ only: ['none'] }), /no case none; there are quit, signed, signed-back/)
})

test('a failed case is told without its secrets, and the one with a real publisher only by its place', () => {
  const error = new Error("a s3cret of CN=Somebody\n    at x (file:///C:/Somebody/windows.mjs:1:1)")
  error.stack = `Error: ${error.message}\n    at Chain.one (file:///C:/karui/scripts/update-chain/windows.mjs:12:3)\n    at node:internal/x:1:2\n    at async back (file:///C:/karui/scripts/update-chain/windows.mjs:34:5)`
  const told = failureLines({ error, state: 'running: s3cret', secrets: ['s3cret'] }).join('\n')
  assert.match(told, /^ {2}a \[secret\] of CN=Somebody\n/)
  assert.match(told, /running: \[secret\]/)
  assert.match(told, /windows\.mjs:34:5/)
  const quiet = failureLines({ error, state: 'running: Somebody', secrets: [], quiet: true })
  assert.deepEqual(quiet, ["  what failed isn't shown, as it could name the publisher; it was at windows.mjs:12, windows.mjs:34"])
  // The files a case compares are shown as a diff, which node:assert puts in the message.
  let diff
  try {
    assert.deepEqual(['Somebody'], ['Somebody else'])
  } catch (e) {
    diff = e
  }
  assert.doesNotMatch(failureLines({ error: diff, secrets: [], quiet: true }).join('\n'), /Somebody/)
})

test("only HML's own processes are seen as its own", () => {
  const at = placesOf('C:\\Users\\someone')
  const local = 'c:\\users\\SOMEONE\\AppData\\Local'
  const all = [
    { pid: 1, exe: `${local}\\Programs\\hml\\hml.exe`, command: '"hml.exe"' },
    { pid: 2, exe: `${local}\\Programs\\hml\\hml.exe`, command: '"hml.exe" --type=gpu-process' },
    { pid: 3, exe: `${local}\\Programs\\hml\\hml.exe`, command: '"hml.exe" --cli games' },
    { pid: 4, exe: `${local}\\Programs\\hml\\hml-rescue.exe`, command: 'hml-rescue.exe' },
    { pid: 5, exe: `${local}\\hml-updater\\pending\\hml-1.90.0-setup.exe`, command: 'x' },
    { pid: 6, exe: `${local}\\karui\\hml-electron-setup.exe`, command: 'x' },
    { pid: 7, exe: `${local}\\Programs\\hml-other\\hml.exe`, command: '"hml.exe"' },
    { pid: 8, exe: 'D:\\hml\\hml.exe', command: '"hml.exe"' }
  ]
  const pids = (found) => found.map(({ pid }) => pid)
  assert.deepEqual(pids(ownProcesses(all, at)), [1, 2, 3, 4, 5, 6])
  assert.deepEqual(pids(mainProcesses(all, at)), [1])
  assert.deepEqual(pids(installers(all, at)), [5, 6])
  // Behind a link Windows gives the path without it.
  const linked = placesOf('C:\\Users\\someone', { install: 'D:\\link\\hml', real: 'D:/hml' })
  assert.deepEqual(pids(mainProcesses(all, linked)), [8])
  assert.deepEqual(pids(ownProcesses(all, linked)), [8, 5, 6])
})

// What hook.cjs needs of an app and its engine.
const ELECTRON = `const { EventEmitter } = require('node:events')
class BrowserWindow {
  webContents = Object.assign(new EventEmitter(), { send() {} })
  async loadFile() { this.webContents.emit('did-finish-load') }
}
const app = Object.assign(new EventEmitter(), {
  getVersion: () => '1.90.0', requestSingleInstanceLock: () => true, releaseSingleInstanceLock() {}, whenReady: async () => {},
  quit() { app.emit('quit'); process.exit(0) }
})
module.exports = { app, BrowserWindow, ipcMain: { handle() {} }, safeStorage: {} }`
const MAIN = `const { app, BrowserWindow, ipcMain } = require('electron')
app.requestSingleInstanceLock()
ipcMain.handle('double', (_event, n) => n * 2)
new BrowserWindow().loadFile('x')`

/** An app with the hook where windows-builds.mjs puts it. */
function fakeApp(name, manifest = {}) {
  const app = join(folder, name)
  for (const path of ['resources', 'out', 'node_modules/electron']) mkdirSync(join(app, path), { recursive: true })
  copyFileSync(new URL('hook.cjs', import.meta.url), join(app, 'resources/hook.cjs'))
  writeFileSync(join(app, 'package.json'), JSON.stringify({ name: 'fake', hmlChainMain: './out/main.js', ...manifest }))
  writeFileSync(join(app, 'out/main.js'), MAIN)
  writeFileSync(join(app, 'node_modules/electron/index.js'), ELECTRON)
  return join(app, 'resources/hook.cjs')
}

test('the hook answers, and notices another one that uses the data folder', { timeout: 60_000 }, async () => {
  const chain = openChain(join(folder, 'chain'))
  // By its package.json, as after an installer started it.
  const hook = fakeApp('app', { hmlChainDir: chain.folder })
  const { HML_CHAIN_DIR, ...env } = process.env
  const first = spawn(process.execPath, [hook], { env, stdio: 'ignore' })
  const ended = new Promise((done) => first.on('exit', done))
  try {
    await waitFor(() => chain.journal('listening').length === 1 && chain.journal('loaded').length === 1, 20_000, 'the first app')
    assert.equal(await chain.ask(first.pid, 'invoke', { channel: 'double', args: [21] }), 42)
    await assert.rejects(chain.ask(first.pid, 'invoke', { channel: 'none' }), /HML answers no none/)
    const second = chain.start(process.execPath, [hook])
    try {
      await waitFor(() => chain.journal('listening').length === 2, 20_000, 'the second app')
      assert.deepEqual(chain.journal('lock').map(({ pid, beside }) => ({ pid, beside })), [{ pid: first.pid, beside: [] }, { pid: second, beside: [first.pid] }])
    } finally {
      process.kill(second, 'SIGKILL')
    }
    await chain.ask(first.pid, 'delayExit', { seconds: 3 })
    const asked = Date.now()
    await chain.ask(first.pid, 'quit')
    // Before the app ends, during which it answers nothing.
    assert.ok(Date.now() - asked < 2000, `it answered after ${Date.now() - asked} ms`)
    assert.equal(await ended, 0)
    assert.ok(Date.now() - chain.journal('exit-delayed')[0].at >= 3000)
    // Neither of them runs now: the first one said so, the second one couldn't.
    const third = chain.start(process.execPath, [hook])
    try {
      await waitFor(() => chain.journal('lock').length === 3, 20_000, 'the third app')
      assert.deepEqual(chain.journal('lock')[2].beside, [])
    } finally {
      process.kill(third, 'SIGKILL')
    }
  } finally {
    first.kill('SIGKILL')
  }
})

test('what the programs of a case said can be forgotten', async () => {
  const chain = openChain(join(folder, 'forgetful'))
  const say = (text) => chain.start(process.execPath, ['-e', `console.log('${text}')`])
  say('first')
  await waitFor(() => chain.output().includes('first'), 20_000, 'the output')
  chain.forgetOutput()
  assert.equal(chain.output(), '')
  // One that still runs may go on.
  say('second')
  await waitFor(() => readFileSync(join(chain.folder, 'output'), 'utf8').includes('second'), 20_000, 'more output')
  assert.equal(chain.output(), '')
})

test('without a folder the hook does nothing', async () => {
  const hook = fakeApp('plain')
  const { HML_CHAIN_DIR, ...env } = process.env
  writeFileSync(join(folder, 'plain/out/main.js'), "console.log('the app runs')")
  const run = await new Promise((done) => execFile(process.execPath, [hook], { env }, (error, stdout) => done({ error, stdout })))
  assert.deepEqual(run, { error: null, stdout: 'the app runs\n' })
})

test('an installed KarUI HML gets the hook and another version, and says whom it takes updates from', () => {
  const [repo, install] = [fileURLToPath(new URL('../..', import.meta.url)), join(folder, 'installed')]
  const [app, config] = [join(install, 'resources/app'), join(install, 'resources/app-update.yml')]
  mkdirSync(app, { recursive: true })
  writeFileSync(join(app, 'package.json'), JSON.stringify({ name: 'fake', version: '1.90.0', main: './out/main.js' }))
  writeFileSync(config, 'provider: github\nowner: someone\nchannel: karui\nupdaterCacheDirName: fake-updater\npublisherName:\n  - Somebody\n')
  hookKarui(install, '1.89.0')
  assert.deepEqual(JSON.parse(readFileSync(join(app, 'package.json'), 'utf8')), { name: 'fake', version: '1.89.0', main: './hook.cjs', hmlChainMain: './out/main.js' })
  assert.throws(() => hookKarui(install, '1.89.0'), /must not/)
  assert.deepEqual(followFeed(repo, install), ['Somebody'])
  assert.equal(followFeed(repo, install, { publisherName: ['Somebody'] }), undefined)
  assert.match(readFileSync(config, 'utf8'), /^provider: generic\nurl: http:\/\/127\.0\.0\.1:\d+\nchannel: karui\nupdaterCacheDirName: fake-updater\npublisherName:\n  - Somebody\n$/)
  // The parser's own error shows the lines around the mistake.
  writeFileSync(config, 'publisherName: Somebody\n  oops: [\n')
  assert.throws(() => followFeed(repo, install), (error) => /is not YAML$/.test(error.message) && !/Somebody/.test(`${error.stack}${error.cause}`))
})

test('Windows says what runs and what is installed', { ...onWindows, timeout: 60_000 }, async () => {
  const own = (await processes()).find(({ pid }) => pid === process.pid)
  assert.equal(own.exe.toLowerCase(), process.execPath.toLowerCase())
  assert.match(own.command, /windows\.test\.mjs/)
  assert.deepEqual(await installRecord(join(folder, 'nowhere [1]')), { entries: [], shortcuts: [] })
})

// Whether Windows asks first which app to use is seen here too: then nothing would get the link.
test('Windows opens a link with the program its scheme names, and waits for nothing', { ...onWindows, timeout: 60_000 }, async () => {
  const scheme = `hml-chain-${process.pid}`
  const key = `HKCU\\Software\\Classes\\${scheme}`
  const [script, got] = [join(folder, 'caf\u00e9 link.cjs'), join(folder, 'link')]
  // It stays for a while, as HML does.
  writeFileSync(script, `require('node:fs').writeFileSync(${JSON.stringify(got)}, process.argv[2]); setTimeout(() => {}, 5000)`)
  const command = `"${process.execPath}" "${script}" "%1"`
  assert.equal(await handlerOf(scheme), null)
  try {
    for (const args of [['/ve', '/d', `URL:${scheme}`], ['/v', 'URL Protocol', '/d', '']]) execFileSync('reg.exe', ['add', key, ...args, '/f'], { stdio: 'ignore' })
    execFileSync('reg.exe', ['add', `${key}\\shell\\open\\command`, '/ve', '/d', command, '/f'], { stdio: 'ignore' })
    assert.deepEqual(await handlerOf(scheme), { command, isUrl: true })
    const link = `${scheme}://game/mods/1/files/1?key=chain&expires=1&user_id=1`
    const start = Date.now()
    await openLink(link)
    assert.ok(Date.now() - start < 5000)
    await waitFor(() => existsSync(got) && readFileSync(got, 'utf8') === link, 20_000, 'the program to get the link')
  } finally {
    await forgetHandler(scheme)
  }
  assert.equal(await handlerOf(scheme), null)
})

test("the key of an app's secrets is told by itself, however it is protected", { ...onWindows, timeout: 60_000 }, async () => {
  const file = join(folder, 'Local State')
  const protect = 'Add-Type -AssemblyName System.Security; [Convert]::ToBase64String([Text.Encoding]::ASCII.GetBytes("DPAPI") + [Security.Cryptography.ProtectedData]::Protect([byte[]](1..32), $null, "CurrentUser"))'
  const hashes = []
  for (let i = 0; i < 2; i++) {
    const encrypted_key = (await powershell(protect)).trim()
    writeFileSync(file, JSON.stringify({ os_crypt: { encrypted_key } }))
    hashes.push(await keyHash(file))
  }
  const key = createHash('sha256').update(Buffer.from(Array.from({ length: 32 }, (_, i) => i + 1))).digest('hex')
  assert.deepEqual(hashes, [key, key])
  writeFileSync(file, '{}')
  await assert.rejects(keyHash(file), /has no key/)
})

test('an app can be made one that an installer sees but cannot end', { ...onWindows, timeout: 60_000 }, async () => {
  const app = spawn(process.execPath, ['-e', 'setInterval(() => {}, 1000)'], { stdio: 'ignore' })
  const ended = new Promise((done) => app.on('exit', done))
  try {
    await protect(app.pid)
    assert.equal(isRunning(app.pid), true)
    const kill = join(folder, 'kill.cmd')
    writeFileSync(kill, `@taskkill /F /PID ${app.pid}\r\n`)
    const { file, args, env } = withoutDebug(kill)
    const run = spawnSync(file, args, { env: { ...process.env, ...env }, encoding: 'utf8' })
    assert.notEqual(run.status, 0, run.stdout + run.stderr)
    assert.equal(isRunning(app.pid), true)
  } finally {
    // With the handle it was started with.
    app.kill()
  }
  await ended
  assert.equal(isRunning(app.pid), false)
})

test('a program is signed, by nobody that Windows trusts', { ...onWindows, timeout: 60_000 }, async () => {
  const file = join(folder, 'signed.exe')
  copyFileSync(process.execPath, file)
  const size = readFileSync(file).length
  assert.match(await signForTest(file, { trust: false }), /^[0-9A-F]{40}$/)
  assert.notEqual(readFileSync(file).length, size)
})
