// How much of HML's renderer the KarUI adaptations change (the M2 limit: under 10%).
// Usage: node scripts/adaptation-size.mjs --hml <dir> [--base main] [--head karui]
//
// Counts the added plus removed lines under src/renderer in `git diff --numstat <base>...<head>`
// (the head's changes since it left the base), against the ts/tsx line total under src/renderer
// at that point of the base. Prints `changed <n> of <total> renderer lines (<pct>%)` and exits 1
// at 10% or more. A ref missing locally is looked up as origin/<ref>. HML is only read.
import { spawnSync } from 'node:child_process'
import { existsSync } from 'node:fs'
import { homedir } from 'node:os'
import { join, resolve } from 'node:path'

const LIMIT = 0.1
const args = process.argv.slice(2)
function option(name, fallback) {
  const i = args.indexOf(name)
  if (i < 0) return fallback
  if (!args[i + 1]) usage()
  return args[i + 1]
}
function usage() {
  console.error('usage: node scripts/adaptation-size.mjs --hml <dir> [--base main] [--head karui]')
  process.exit(2)
}
const hmlArg = option('--hml')
if (!hmlArg) usage()
const hml = resolve(hmlArg.replace(/^~(?=\/|$)/, homedir()))
if (!existsSync(join(hml, 'package.json'))) {
  console.error(`adaptation-size: ${hml} is not an HML checkout`)
  process.exit(2)
}

function git(...gitArgs) {
  const r = spawnSync('git', ['-C', hml, ...gitArgs], { encoding: 'utf8', maxBuffer: 64 << 20 })
  return r.status === 0 ? r.stdout : null
}
function commitOf(ref) {
  for (const name of [ref, `origin/${ref}`]) {
    const sha = git('rev-parse', '--verify', '--quiet', `${name}^{commit}`)
    if (sha) return sha.trim()
  }
  console.error(`adaptation-size: no commit ${ref} (or origin/${ref}) in ${hml}`)
  process.exit(2)
}
const base = commitOf(option('--base', 'main'))
const head = commitOf(option('--head', 'karui'))
const forkPoint = git('merge-base', base, head)?.trim()
if (!forkPoint) {
  console.error(`adaptation-size: ${base.slice(0, 7)} and ${head.slice(0, 7)} share no history`)
  process.exit(2)
}

// `git grep -c ''` prints `<rev>:<path>:<lines>` for every non-empty file.
const counts = git('grep', '-c', '', forkPoint, '--', 'src/renderer/*.ts', 'src/renderer/*.tsx')
if (counts === null) {
  console.error(`adaptation-size: no ts/tsx files under src/renderer at ${forkPoint.slice(0, 7)}`)
  process.exit(1)
}
const total = counts
  .split('\n')
  .filter(Boolean)
  .reduce((sum, line) => sum + Number(line.slice(line.lastIndexOf(':') + 1)), 0)

const numstat = git('diff', '--numstat', '--no-renames', forkPoint, head, '--', 'src/renderer')
if (numstat === null) {
  console.error('adaptation-size: git diff failed')
  process.exit(1)
}
let changed = 0
for (const line of numstat.split('\n').filter(Boolean)) {
  const [added, removed] = line.split('\t')
  // Binary files show `-`: they are no lines.
  if (added !== '-') changed += Number(added) + Number(removed)
}

const share = total > 0 ? changed / total : 1
console.log(`changed ${changed} of ${total} renderer lines (${(share * 100).toFixed(2)}%)`)
if (share >= LIMIT) {
  console.error(`adaptation-size: at or over the ${LIMIT * 100}% limit`)
  process.exit(1)
}
