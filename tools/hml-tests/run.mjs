#!/usr/bin/env node
// Runs the bundles bundle.mjs made and prints a table of results.
//
//   node tools/hml-tests/run.mjs --out <dir> --runtime <karui-node path> [--compare-node]
//                                [--hml <dir>] [--filter <substring>] [--timeout <ms>]
//
// Every manifest row with status `ok` runs as `<runtime> <out>/<bundle>`, with the HML checkout as
// the cwd (tests find their fixtures from there). The bundle's shim prints `RESULT <passed>
// <failed>`; a bundle that exits without that line, or exits non-zero, counts as one failure.
// Exits 1 if any test fails.
//
// --compare-node also runs each bundle on `node` and lists every test that passes on one runtime
// only (by the shim's per-test ✓/✗ lines).
// --hml defaults to ~/Documents/GitHub/hml. --timeout (default 300000 ms) kills a bundle that hangs.

import { spawn } from 'node:child_process'
import { existsSync, readFileSync } from 'node:fs'
import { homedir } from 'node:os'
import path from 'node:path'

function parseArgs(argv) {
  const args = {
    out: null,
    runtime: null,
    compareNode: false,
    hml: path.join(homedir(), 'Documents', 'GitHub', 'hml'),
    filter: null,
    timeout: 300000
  }
  for (let i = 0; i < argv.length; i++) {
    const a = argv[i]
    if (a === '--out') args.out = argv[++i]
    else if (a === '--runtime') args.runtime = argv[++i]
    else if (a === '--compare-node') args.compareNode = true
    else if (a === '--hml') args.hml = argv[++i]
    else if (a === '--filter') args.filter = argv[++i]
    else if (a === '--timeout') args.timeout = Number(argv[++i])
    else usage(`unknown argument: ${a}`)
  }
  if (!args.out) usage('--out is required')
  if (!args.runtime) usage('--runtime is required')
  if (!Number.isFinite(args.timeout) || args.timeout <= 0) usage('--timeout needs a positive number of milliseconds')
  args.out = path.resolve(args.out)
  args.hml = path.resolve(args.hml)
  // A path (not a bare command such as `node`) is resolved now, since the cwd changes.
  if (args.runtime.includes('/') || args.runtime.includes('\\')) args.runtime = path.resolve(args.runtime)
  return args
}

function usage(msg) {
  console.error(
    `run.mjs: ${msg}\nusage: node run.mjs --out <dir> --runtime <path> [--compare-node] [--hml <dir>] [--filter <s>] [--timeout <ms>]`
  )
  process.exit(2)
}

function runBundle(runtime, file, cwd, timeout) {
  return new Promise((resolve) => {
    const start = Date.now()
    const child = spawn(runtime, [file], { cwd, stdio: ['ignore', 'pipe', 'pipe'] })
    let stdout = ''
    let stderr = ''
    let timedOut = false
    child.stdout.setEncoding('utf8').on('data', (d) => (stdout += d))
    child.stderr.setEncoding('utf8').on('data', (d) => (stderr += d))
    const timer = setTimeout(() => {
      timedOut = true
      child.kill('SIGKILL')
    }, timeout)
    const finish = (code, signal, spawnError) => {
      clearTimeout(timer)
      resolve(parse({ stdout, stderr, code, signal, timedOut, spawnError, ms: Date.now() - start }))
    }
    child.on('error', (e) => finish(null, null, e))
    child.on('close', (code, signal) => finish(code, signal, null))
  })
}

// Reads the shim's output: per-test ✓/✗ lines and the RESULT line.
function parse(r) {
  const tests = new Map()
  let result = null
  for (const line of r.stdout.split('\n')) {
    const m = /^RESULT (\d+) (\d+)$/.exec(line)
    if (m) result = { passed: Number(m[1]), failed: Number(m[2]) }
    else if (line.startsWith('✓ ')) tests.set(line.slice(2), 'pass')
    else if (line.startsWith('✗ ')) tests.set(line.slice(2), 'fail')
  }
  let passed = result?.passed ?? 0
  let failed = result?.failed ?? 0
  let problem = null
  if (r.spawnError) problem = `could not start: ${r.spawnError.message}`
  else if (r.timedOut) problem = 'timed out'
  else if (!result) problem = `no RESULT line (exit ${r.code ?? r.signal})`
  else if (r.code !== 0 && failed === 0) problem = `exit ${r.code ?? r.signal} with no failed test`
  if (problem) failed += 1
  return { ...r, passed, failed, problem, tests }
}

function table(rows, columns) {
  const widths = columns.map((c) => Math.max(c.length, ...rows.map((r) => String(r[c]).length)))
  const line = (cells) =>
    cells.map((v, i) => (i === 0 ? String(v).padEnd(widths[i]) : String(v).padStart(widths[i]))).join('  ')
  return [line(columns), line(widths.map((w) => '-'.repeat(w))), ...rows.map((r) => line(columns.map((c) => r[c])))].join('\n')
}

function tail(text, n) {
  return text.trimEnd().split('\n').slice(-n).map((l) => '    ' + l).join('\n')
}

async function main() {
  const args = parseArgs(process.argv.slice(2))
  const manifestPath = path.join(args.out, 'manifest.json')
  if (!existsSync(manifestPath)) {
    console.error(`run.mjs: ${manifestPath} not found; run bundle.mjs first`)
    process.exit(2)
  }
  const manifest = JSON.parse(readFileSync(manifestPath, 'utf8'))
  let entries = manifest.filter((m) => m.status === 'ok')
  if (args.filter) entries = entries.filter((m) => m.test.includes(args.filter))
  const skipped = manifest.filter((m) => m.status !== 'ok')
  if (entries.length === 0) {
    console.error(`run.mjs: no test files selected${args.filter ? ` (--filter ${JSON.stringify(args.filter)})` : ''}`)
    process.exit(1)
  }

  const rows = []
  const details = []
  const diffs = []
  let totalPassed = 0
  let totalFailed = 0
  for (const m of entries) {
    const file = path.join(args.out, m.bundle)
    const r = await runBundle(args.runtime, file, args.hml, args.timeout)
    totalPassed += r.passed
    totalFailed += r.failed
    const row = { test: m.test, passed: r.passed, failed: r.failed, ms: r.ms }
    if (r.problem) row.test += ` (${r.problem})`
    if (args.compareNode) {
      const n = await runBundle('node', file, args.hml, args.timeout)
      row['node passed'] = n.passed
      row['node failed'] = n.failed
      const names = new Set([...r.tests.keys(), ...n.tests.keys()])
      for (const name of names) {
        const a = r.tests.get(name) ?? 'missing'
        const b = n.tests.get(name) ?? 'missing'
        if ((a === 'pass') !== (b === 'pass')) diffs.push(`${m.test}: ${name} — runtime ${a}, node ${b}`)
      }
    }
    rows.push(row)
    if (r.failed > 0) {
      const failLines = r.stdout
        .split('\n')
        .filter((l, i, all) => l.startsWith('✗ ') || (l.startsWith('    ') && all.slice(0, i).some((p) => p.startsWith('✗ '))))
      details.push(
        `${m.test}${r.problem ? ` (${r.problem})` : ''}\n` +
          (failLines.length ? failLines.slice(0, 40).map((l) => '  ' + l).join('\n') + '\n' : '') +
          (r.stderr.trim() ? `  stderr:\n${tail(r.stderr, 15)}\n` : '')
      )
    }
  }

  const columns = ['test', 'passed', 'failed', 'ms']
  if (args.compareNode) columns.push('node passed', 'node failed')
  console.log(table(rows, columns))
  console.log(
    `\n${entries.length} files: ${totalPassed} passed, ${totalFailed} failed` +
      (skipped.length ? ` (${skipped.length} not run: ${skipped.map((s) => `${s.test} [${s.status}]`).join(', ')})` : '')
  )
  if (details.length) console.log(`\nFailures:\n\n${details.join('\n')}`)
  if (args.compareNode) {
    if (diffs.length) console.log(`\nPasses on one runtime only (${diffs.length}):\n${diffs.map((d) => '  ' + d).join('\n')}`)
    else console.log('\nEvery test has the same result on both runtimes.')
  }
  process.exitCode = totalFailed > 0 ? 1 : 0
}

await main()
