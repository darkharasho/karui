// Stages HML built two ways from one commit, under target/stage/ (or --out):
//   electron/  HML's package.json, out/ from `electron-vite build`, a node_modules link
//   karui/     the same, but out/renderer/ is the KarUI build (apps/hml)
// Usage: node scripts/stage-hml.mjs --hml <dir> [--ref <commit-ish>] [--out <dir>] [--pulse-dot]
// --pulse-dot adds one always-animating dot to the game grid's header in the copy, for the idle-CPU
// measurement (stage it with --out, beside the plain stage).
//
// HML is only ever read. electron-vite writes a temp copy of its config next to the config file,
// so both builds run from a copy of HML's sources (target/stage/.src) with HML's node_modules
// linked, and the KarUI build writes through KARUI_OUT. A guard fails the script if HML changed.
// Without --ref the copy is HML's working tree; with it, the tree at that commit (say a pinned
// commit on the `karui` branch), read through a temporary index outside HML, so HML's checkout,
// index and branch stay as they are. node_modules is always the checkout's.
import { spawnSync } from 'node:child_process'
import { cpSync, existsSync, readFileSync, readdirSync, statSync, mkdirSync, rmSync, symlinkSync, writeFileSync } from 'node:fs'
import { dirname, isAbsolute, join, relative, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { homedir } from 'node:os'

const repo = resolve(dirname(fileURLToPath(import.meta.url)), '..')
const args = process.argv.slice(2)
const usage = 'usage: node scripts/stage-hml.mjs --hml <dir> [--ref <commit-ish>] [--out <dir>] [--pulse-dot]'
const option = (name) => {
  const i = args.indexOf(name)
  if (i >= 0 && !args[i + 1]) {
    console.error(usage)
    process.exit(2)
  }
  return i < 0 ? undefined : args[i + 1]
}
const hmlArg = option('--hml')
const ref = option('--ref')
const out = option('--out')
const pulseDot = args.includes('--pulse-dot')
if (!hmlArg) {
  console.error(usage)
  process.exit(2)
}
const hml = resolve(hmlArg.replace(/^~(?=\/|$)/, homedir()))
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

const stage = resolve(repo, out ?? 'target/stage')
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

const commit = spawnSync('git', ['-C', hml, 'rev-parse', '--verify', '--quiet', `${ref ?? 'HEAD'}^{commit}`], {
  encoding: 'utf8'
})
if (commit.status !== 0) {
  console.error(ref ? `stage-hml: no commit ${ref} in ${hml}` : 'stage-hml: cannot read the HML commit')
  process.exit(ref ? 2 : 1)
}
const hmlCommit = commit.stdout.trim()

/** Writes HML's tree at `hmlCommit` under `dir` through a temporary index (HML's own is untouched). */
function exportCommit(dir) {
  const index = join(stage, '.src.index')
  const env = { ...process.env, GIT_INDEX_FILE: index }
  try {
    run('git', ['-C', hml, 'read-tree', hmlCommit], { env })
    run('git', ['-C', hml, 'checkout-index', '--all', '--force', `--prefix=${dir.replaceAll('\\', '/')}/`], { env })
  } finally {
    rmSync(index, { force: true })
  }
  const lock = (p) => (existsSync(p) ? readFileSync(p, 'utf8') : '')
  if (lock(join(dir, 'package-lock.json')) !== lock(join(hml, 'package-lock.json'))) {
    console.warn(`stage-hml: warning: package-lock.json at ${ref} differs from the checkout's; node_modules is the checkout's`)
  }
}

function prepare(name) {
  const dir = join(stage, name)
  rmSync(dir, { recursive: true, force: true })
  mkdirSync(dir, { recursive: true })
  cpSync(join(src, 'package.json'), join(dir, 'package.json'))
  // A junction on Windows (no privilege needed); a plain symlink elsewhere.
  symlinkSync(join(hml, 'node_modules'), join(dir, 'node_modules'), 'junction')
  return dir
}

/** The idle-CPU measurement's dot (the one in HML's install ProgressLine), after the grid's title. */
function addPulseDot(dir) {
  const file = join(dir, 'src/renderer/src/components/GamePicker.tsx')
  const anchor = '<h1 className="shrink-0 text-base font-semibold tracking-tight">Choose a game</h1>'
  const dot = '<span className="size-1.5 shrink-0 animate-pulse rounded-full bg-ember" />'
  const parts = existsSync(file) ? readFileSync(file, 'utf8').split(anchor) : []
  if (parts.length !== 2) {
    throw new Error(`--pulse-dot: expected the grid header's title exactly once in ${file}: ${anchor}`)
  }
  writeFileSync(file, parts.join(`${anchor}\n        ${dot}`))
}

const src = join(stage, '.src')
let electron, karui
try {
  rmSync(src, { recursive: true, force: true })
  mkdirSync(src, { recursive: true })
  if (ref) {
    exportCommit(src)
  } else {
    // worker/src is imported by src/shared (a relative ../../worker path).
    for (const name of ['src', 'worker/src', 'resources', 'electron.vite.config.ts', 'package.json', 'tsconfig.json', 'tsconfig.node.json', 'tsconfig.web.json']) {
      if (existsSync(join(hml, name))) mkdirSync(dirname(join(src, name)), { recursive: true })
      if (existsSync(join(hml, name))) cpSync(join(hml, name), join(src, name), { recursive: true })
    }
  }
  if (pulseDot) addPulseDot(src)
  electron = prepare('electron')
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
    { cwd: repo, env: { ...process.env, HML_DIR: src, KARUI_OUT: join(karui, 'out/renderer') } }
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
  writeFileSync(join(dir, 'stage.json'), JSON.stringify({ hmlCommit, builtAt, ...(pulseDot && { pulseDot }) }, null, 2) + '\n')
}
console.log(`stage-hml: staged HML ${hmlCommit.slice(0, 7)} into ${stage}/{electron,karui}${pulseDot ? ' with the pulse dot' : ''}`)
