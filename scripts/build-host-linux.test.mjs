// node --test scripts/build-host-linux.test.mjs
// Which licences file stays beside the programs. The script runs in a folder of its own, with stand-ins
// for all that would build something.
import assert from 'node:assert/strict'
import { spawnSync } from 'node:child_process'
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, statSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { after, beforeEach, test } from 'node:test'
import { fileURLToPath } from 'node:url'

const root = mkdtempSync(join(tmpdir(), 'build-host-linux-'))
const [bin, out, tmp] = ['bin', 'target/host-linux', 'tmp'].map((name) => join(root, name))
const licences = join(out, 'THIRD-PARTY-LICENSES.txt')
after(() => rmSync(root, { recursive: true, force: true }))

const STAND_INS = {
  // licences.mjs, whose last argument is the file.
  node: '[ -z "$NO_LICENCES" ] || exit 1; for file; do :; done; echo new > "$file"',
  // What `--programs` does in the container, if it succeeds.
  podman: '[ "$1" = run ] || exit 0; [ -z "$NO_PROGRAMS" ] || exit 1; rm -f "$OUT"/*.txt; echo karui > "$OUT/karui"',
  cargo: `mkdir -p target/release target/x86_64-unknown-linux-musl/rescue
echo karui > target/release/karui; echo rescue > target/x86_64-unknown-linux-musl/rescue/karui-rescue`,
  rustup: 'exit 0',
  readelf: 'exit 0',
  // The first tool after the programs are in place: what comes next needs real ones.
  strip: 'exit 7'
}

beforeEach(() => {
  rmSync(root, { recursive: true, force: true })
  for (const folder of [bin, out, tmp, join(root, 'scripts')]) mkdirSync(folder, { recursive: true })
  copyFileSync(fileURLToPath(new URL('build-host-linux.sh', import.meta.url)), join(root, 'scripts/build-host-linux.sh'))
  for (const [name, script] of Object.entries(STAND_INS)) writeFileSync(join(bin, name), `#!/bin/sh\n${script}\n`, { mode: 0o755 })
  for (const name of ['karui', 'karui-rescue', 'THIRD-PARTY-LICENSES.txt']) writeFileSync(join(out, name), 'old\n')
})

const build = (args, env = {}) => {
  const script = join(root, 'scripts/build-host-linux.sh')
  const { CARGO_TARGET_DIR, ...rest } = process.env
  return spawnSync('bash', [script, ...args], { encoding: 'utf8', env: { ...rest, PATH: `${bin}:/usr/bin:/bin`, TMPDIR: tmp, OUT: out, ...env } })
}

test('new programs do not stay beside the licences of the old ones', () => {
  assert.equal(build(['--programs']).status, 7)
  assert.equal(readFileSync(join(out, 'karui'), 'utf8'), 'karui\n')
  assert.equal(existsSync(licences), false)
})

test('a whole build has its own licences', () => {
  const { status, stderr } = build([])
  assert.equal(status, 0, stderr)
  assert.equal(readFileSync(join(out, 'karui'), 'utf8'), 'karui\n')
  assert.equal(readFileSync(licences, 'utf8'), 'new\n')
  assert.equal(statSync(licences).mode & 0o777, 0o644)
  assert.deepEqual(readdirSync(tmp), [])
})

test('a build that fails leaves no new licences beside old programs', () => {
  for (const [env, args] of [[{ NO_LICENCES: '1' }, []], [{ NO_LICENCES: '1' }, ['--direct']], [{ NO_PROGRAMS: '1' }, []]]) {
    assert.notEqual(build(args, env).status, 0)
    for (const file of [join(out, 'karui'), licences]) assert.equal(readFileSync(file, 'utf8'), 'old\n')
    assert.deepEqual(readdirSync(tmp), [])
  }
})
