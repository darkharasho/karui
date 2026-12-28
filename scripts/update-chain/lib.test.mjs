// node --test scripts/update-chain/lib.test.mjs
// A session ends every process it can see, so outside the sandbox there must be none. Here
// `process.kill` only takes notes: even without the check nothing would be killed.
import assert from 'node:assert/strict'
import { existsSync, mkdtempSync, rmSync } from 'node:fs'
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
