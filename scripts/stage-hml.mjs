// Stages HML built two ways from one commit, under target/stage/:
//   electron/  HML's package.json, out/ from `electron-vite build`, a node_modules link
//   karui/     the same, but out/renderer/ is the KarUI build (apps/hml)
// Usage: node scripts/stage-hml.mjs --hml <dir>
//
// HML is only ever read. Its `electron-vite build` runs with cwd in the checkout but `--outDir`
// sends every output file into the stage, and the KarUI build writes through KARUI_OUT.
import { spawnSync } from 'node:child_process'
import { cpSync, existsSync, mkdirSync, rmSync, symlinkSync, writeFileSync } from 'node:fs'
import { dirname, join, resolve } from 'node:path'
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
    console.error(`stage-hml: ${cmd} ${cmdArgs.join(' ')} failed (${r.status ?? r.signal})`)
    process.exit(1)
  }
  return r
}

const commit = spawnSync('git', ['-C', hml, 'rev-parse', 'HEAD'], { encoding: 'utf8' })
if (commit.status !== 0) {
  console.error('stage-hml: cannot read the HML commit')
  process.exit(1)
}
const hmlCommit = commit.stdout.trim()
const stage = join(repo, 'target/stage')

function prepare(name) {
  const dir = join(stage, name)
  rmSync(dir, { recursive: true, force: true })
  mkdirSync(dir, { recursive: true })
  cpSync(join(hml, 'package.json'), join(dir, 'package.json'))
  // A junction on Windows (no privilege needed); a plain symlink elsewhere.
  symlinkSync(join(hml, 'node_modules'), join(dir, 'node_modules'), 'junction')
  return dir
}

const electron = prepare('electron')
run(join(hml, 'node_modules/.bin/electron-vite'), ['build', '--outDir', join(electron, 'out')], {
  cwd: hml,
  shell: process.platform === 'win32'
})

const karui = prepare('karui')
// Main and preload are the same build; only the renderer differs.
cpSync(join(electron, 'out'), join(karui, 'out'), { recursive: true })
rmSync(join(karui, 'out/renderer'), { recursive: true, force: true })
run(
  process.execPath,
  [join(repo, 'apps/hml/node_modules/vite/bin/vite.js'), 'build', '--config', join(repo, 'apps/hml/vite.config.ts')],
  { cwd: repo, env: { ...process.env, HML_DIR: hml, KARUI_OUT: join(karui, 'out/renderer') } }
)

const builtAt = new Date().toISOString()
for (const dir of [electron, karui]) {
  writeFileSync(join(dir, 'stage.json'), JSON.stringify({ hmlCommit, builtAt }, null, 2) + '\n')
}
console.log(`stage-hml: staged HML ${hmlCommit.slice(0, 7)} into ${stage}/{electron,karui}`)
