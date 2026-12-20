// Stages HML built two ways from one commit, under target/stage/:
//   electron/  HML's package.json, out/ from `electron-vite build`, a node_modules link
//   karui/     the same, but out/renderer/ is the KarUI build (apps/hml)
// Usage: node scripts/stage-hml.mjs --hml <dir>
//
// HML is only ever read. electron-vite writes a temp copy of its config next to the config file,
// so it builds a copy of HML's sources (target/stage/.src) with HML's node_modules linked, and
// the KarUI build writes through KARUI_OUT. A guard fails the script if HML changed.
import { spawnSync } from 'node:child_process'
import { cpSync, existsSync, readdirSync, statSync, mkdirSync, rmSync, symlinkSync, writeFileSync } from 'node:fs'
import { dirname, isAbsolute, join, relative, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { homedir } from 'node:os'

const repo = resolve(dirname(fileURLToPath(import.meta.url)), '..')
const args = process.argv.slice(2)
const flag = args.indexOf('--hml')
if (flag < 0 || !args[flag + 1]) {
  console.error('usage: node scripts/stage-hml.mjs --hml <dir>')
  process.exit(2)
}
const hml = resolve(args[flag + 1].replace(/^~(?=\/|$)/, homedir()))
if (!existsSync(join(hml, 'package.json'))) {
  console.error(`stage-hml: ${hml} is not an HML checkout`)
  process.exit(2)
}

function run(cmd, cmdArgs, opts = {}) {
  const r = spawnSync(cmd, cmdArgs, { stdio: 'inherit', ...opts })
  if (r.status !== 0) {
    throw new Error(`${cmd} ${cmdArgs.join(' ')} failed (${r.status ?? r.signal})`)
  }
  return r
}

const stage = join(repo, 'target/stage')
const inside = (parent, child) => {
  const rel = relative(parent, child)
  return rel === '' || (!rel.startsWith('..') && !isAbsolute(rel))
}
if (inside(hml, stage)) {
  console.error(`stage-hml: the stage dir (${stage}) is inside HML (${hml}); HML is read-only`)
  process.exit(2)
}

/**
 * What a write to HML would change: git's view (tracked, untracked, ignored), plus the mtimes of
 * the root and of node_modules and its cache dirs, which `git status --ignored` collapses.
 */
function hmlFingerprint() {
  const s = spawnSync('git', ['-C', hml, 'status', '--porcelain', '--ignored'], { encoding: 'utf8' })
  if (s.status !== 0) {
    console.error(`stage-hml: git status failed in ${hml}: ${s.stderr || s.error}`)
    process.exit(1)
  }
  const mtimes = ['', 'node_modules', 'node_modules/.vite', 'node_modules/.vite-temp', 'node_modules/.cache']
    .map((p) => (existsSync(join(hml, p)) ? statSync(join(hml, p)).mtimeMs : 'absent'))
  return `${s.stdout}\n${mtimes.join(' ')}`
}
const before = hmlFingerprint()

const commit = spawnSync('git', ['-C', hml, 'rev-parse', 'HEAD'], { encoding: 'utf8' })
if (commit.status !== 0) {
  console.error('stage-hml: cannot read the HML commit')
  process.exit(1)
}
const hmlCommit = commit.stdout.trim()

function prepare(name) {
  const dir = join(stage, name)
  rmSync(dir, { recursive: true, force: true })
  mkdirSync(dir, { recursive: true })
  cpSync(join(hml, 'package.json'), join(dir, 'package.json'))
  // A junction on Windows (no privilege needed); a plain symlink elsewhere.
  symlinkSync(join(hml, 'node_modules'), join(dir, 'node_modules'), 'junction')
  return dir
}

const src = join(stage, '.src')
let electron, karui
try {
  electron = prepare('electron')
  rmSync(src, { recursive: true, force: true })
  mkdirSync(src, { recursive: true })
  // worker/src is imported by src/shared (a relative ../../worker path).
  for (const name of ['src', 'worker/src', 'resources', 'electron.vite.config.ts', 'package.json', 'tsconfig.json', 'tsconfig.node.json', 'tsconfig.web.json']) {
    if (existsSync(join(hml, name))) mkdirSync(dirname(join(src, name)), { recursive: true })
    if (existsSync(join(hml, name))) cpSync(join(hml, name), join(src, name), { recursive: true })
  }
  // A real node_modules of per-entry links, so Vite's cache (node_modules/.vite) and temp config
  // files land in the copy and never reach HML through a directory link.
  mkdirSync(join(src, 'node_modules'))
  for (const entry of readdirSync(join(hml, 'node_modules'))) {
    if (entry === '.vite' || entry === '.vite-temp' || entry === '.cache') continue
    symlinkSync(join(hml, 'node_modules', entry), join(src, 'node_modules', entry), 'junction')
  }
  run(join(src, 'node_modules/.bin/electron-vite'), ['build', '--outDir', join(electron, 'out')], {
    cwd: src,
    shell: process.platform === 'win32'
  })

  karui = prepare('karui')
  // Main and preload are the same build; only the renderer differs.
  cpSync(join(electron, 'out'), join(karui, 'out'), { recursive: true })
  rmSync(join(karui, 'out/renderer'), { recursive: true, force: true })
  run(
    process.execPath,
    [join(repo, 'apps/hml/node_modules/vite/bin/vite.js'), 'build', '--config', join(repo, 'apps/hml/vite.config.ts')],
    { cwd: repo, env: { ...process.env, HML_DIR: hml, KARUI_OUT: join(karui, 'out/renderer') } }
  )
} catch (e) {
  console.error(`stage-hml: ${e.message}`)
  process.exitCode = 1
} finally {
  rmSync(src, { recursive: true, force: true })
}
if (hmlFingerprint() !== before) {
  console.error('stage-hml: HML changed during staging (git status --ignored or node_modules mtimes); it must stay read-only')
  process.exit(1)
}
if (process.exitCode) process.exit()

const builtAt = new Date().toISOString()
for (const dir of [electron, karui]) {
  writeFileSync(join(dir, 'stage.json'), JSON.stringify({ hmlCommit, builtAt }, null, 2) + '\n')
}
console.log(`stage-hml: staged HML ${hmlCommit.slice(0, 7)} into ${stage}/{electron,karui}`)
