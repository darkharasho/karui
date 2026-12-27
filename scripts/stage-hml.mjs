// Stages HML built two ways from one commit, under target/stage/ (or --out):
//   electron/  HML's package.json, out/ from `electron-vite build`, a node_modules link
//   karui/     the same, but out/renderer/ is the KarUI build (apps/hml)
// Usage: node scripts/stage-hml.mjs --hml <dir> [--ref <commit-ish>] [--out <dir>] [--pulse-dot]
// --pulse-dot adds one always-animating dot to the game grid's header in the copy, for the idle-CPU
// measurement (stage it with --out, beside the plain stage).
//
// The build is packages/packager's buildApp, which only ever reads HML.
// Without --ref the copy is HML's working tree; with it, the tree at that commit (say a pinned
// commit on the `karui` branch), read through a temporary index outside HML, so HML's checkout,
// index and branch stay as they are. node_modules is always the checkout's.
import { existsSync, readFileSync, writeFileSync } from 'node:fs'
import { dirname, join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { homedir } from 'node:os'
import { UsageError, buildApp, resolveCommit } from '../packages/packager/src/build-app.mjs'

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

const stage = resolve(repo, out ?? 'target/stage')
try {
  const hmlCommit = resolveCommit(hml, ref)
  const { electron, karui } = buildApp({ app: hml, ref, out: stage, edit: pulseDot ? addPulseDot : undefined })
  const builtAt = new Date().toISOString()
  for (const dir of [electron, karui]) {
    writeFileSync(join(dir, 'stage.json'), JSON.stringify({ hmlCommit, builtAt, ...(pulseDot && { pulseDot }) }, null, 2) + '\n')
  }
  console.log(`stage-hml: staged HML ${hmlCommit.slice(0, 7)} into ${stage}/{electron,karui}${pulseDot ? ' with the pulse dot' : ''}`)
} catch (e) {
  console.error(`stage-hml: ${e.message}`)
  process.exitCode = e instanceof UsageError ? 2 : 1
}
