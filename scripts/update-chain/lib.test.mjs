// node --test scripts/update-chain/lib.test.mjs
// A session ends every process it can see, so outside the sandbox there must be none. Here
// `process.kill` only takes notes: even without the check nothing would be killed.
import assert from 'node:assert/strict'
import { existsSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { mock, test } from 'node:test'
import * as lib from './lib.mjs'

const kill = mock.method(process, 'kill', () => true)

test('no session starts outside the sandbox', async () => {
  const folder = mkdtempSync(join(tmpdir(), 'update-chain-'))
  try {
    const root = join(folder, 'session')
    await assert.rejects(lib.isolatedSession({ root, fakes: '/nonexistent' }), /not in the sandbox/)
    assert.equal(existsSync(root), false)
    assert.equal(kill.mock.callCount(), 0)
  } finally {
    rmSync(folder, { recursive: true, force: true })
  }
})

test('nothing is killed outside the sandbox', () => {
  assert.throws(() => lib.killAll(), /not in the sandbox/)
  assert.equal(kill.mock.callCount(), 0)
})

test('only the sandbox counts', () => {
  const script = lib.SANDBOX
  const right = { first: ['sh', script, '/tmp'], self: '7', pid: 7 }
  assert.equal(lib.isSandbox(right), true)
  for (const wrong of [
    { first: ['/usr/lib/systemd/systemd'] },
    { first: ['sh', '/elsewhere/sandbox.sh'] },
    { first: ['sh', '-c', script] },
    { first: [] },
    // A /proc of another PID namespace, whose numbers mean other processes.
    { self: '4711' }
  ]) {
    assert.equal(lib.isSandbox({ ...right, ...wrong }), false, JSON.stringify(wrong))
  }
})

test('what is printed has no secrets', () => {
  assert.equal(lib.redact('a s3cret, a+/key= and s3cret', ['s3cret', 'a+/key=', '']), 'a [secret], [secret] and [secret]')
})

test('the files that only KarUI has are told by their names', () => {
  const electron = ['hml', 'resources/app.asar', 'resources/app-update.yml', 'chrome_crashpad_handler', 'LICENSES.chromium.html', 'LICENSE.electron.txt', 'locales/en-US.pak', 'hml.exe', 'resources\\elevate.exe', 'Uninstall HML.exe']
  const karui = ['hml-host', 'hml-host.exe', 'hml-rescue.exe', 'karui-rescue', 'THIRD-PARTY-LICENSES.txt', 'resources/app/node_modules/@karui/dom/index.js', 'resources\\karui\\page.js', 'hml-KarUI.txt']
  assert.deepEqual(lib.karuiFiles([...electron, ...karui]), karui)
})

test('an installed KarUI has the licences of what is in it', () => {
  const folder = mkdtempSync(join(tmpdir(), 'update-chain-'))
  try {
    const file = join(folder, 'THIRD-PARTY-LICENSES.txt')
    assert.throws(() => lib.checkLicences(folder), /has no THIRD-PARTY-LICENSES\.txt/)
    writeFileSync(file, '')
    assert.throws(() => lib.checkLicences(folder), /THIRD-PARTY-LICENSES\.txt .*is empty/)
    writeFileSync(file, 'MIT')
    lib.checkLicences(folder)
  } finally {
    rmSync(folder, { recursive: true, force: true })
  }
})

test("what the default channel's HML may ask of the feed", () => {
  const own = ['latest-linux.yml', 'latest.yml', 'hml-1.90.0.AppImage', 'hml-1.90.0-setup.exe', 'hml-1.12.3-setup.exe.blockmap']
  const stray = ['karui-linux.yml', 'electron.yml', 'hml-karui-1.90.0.AppImage', 'hml-electron-1.90.0-setup.exe', 'hml-1.90.0-karui.AppImage', '']
  assert.deepEqual(lib.strayRequests([...own, ...stray]), stray)
})

test("the steps in HML's README are read whole", () => {
  const text = `# HML

**Linux:**

1. Close HML.
2. Run
   \`it\`, then
wait.

   And look.

3. Start it.

Not a step.

- One more.

**Back:**

1. Close it.

## Next

1. Not this.
`
  assert.deepEqual(lib.stepsBelow(text, '**Linux:**'), ['Close HML.', 'Run `it`, then wait. And look.', 'Start it.', 'One more.'])
  assert.deepEqual(lib.stepsBelow(text, '**Back:**'), ['Close it.'])
  assert.throws(() => lib.stepsBelow(text, '**Windows:**'), /no steps/)
})
