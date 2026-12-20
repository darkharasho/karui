#!/usr/bin/env node
// Bundles HML's main-process vitest tests into one ESM file each, so they can run on karui-node
// (or node) without vitest.
//
//   node tools/hml-tests/bundle.mjs [--hml <dir>] --out <dir>
//
// <out> is emptied first. So that `--out .` or a typo can't wipe a directory, a non-empty <out> is
// only emptied if it holds MARKER, which each run writes there.
//
// For each tests/{main,shared,share}/**/*.test.ts it writes <out>/<same path>.mjs, built with
// esbuild (platform node, format esm, node built-ins external, `vitest` replaced by shim/vitest.js,
// HML's node_modules packages bundled in), and <out>/manifest.json:
//
//   [{ test, bundle, status: 'ok' | 'electron' | 'vi.mock', reason }]
//
// - `vi.mock`: the test source calls vi.mock or vi.hoisted (module mocking needs vitest's loader).
// - `electron`: the bundle imports electron, electron-updater or @electron-toolkit/* (kept external
//   and found in esbuild's metafile), which only exist inside Electron.
// - `ok`: run it with run.mjs.
//
// Tests (and dependencies such as 7zip-bin) use `__dirname`, which an ESM bundle doesn't have.
// Files under the HML checkout that use `__dirname`/`__filename` get them defined relative to the
// current directory, so run bundles with the HML checkout as the cwd (run.mjs does). A banner gives
// the bundle a `require` (createRequire) for bundled CommonJS code that requires built-ins.

import { existsSync, readdirSync, readFileSync, realpathSync, mkdirSync, writeFileSync, rmSync } from 'node:fs'
import { homedir } from 'node:os'
import path from 'node:path'
import { fileURLToPath } from 'node:url'
import * as esbuild from 'esbuild'

const here = path.dirname(fileURLToPath(import.meta.url))
const SHIM = path.join(here, 'shim', 'vitest.js')
const TEST_DIRS = ['main', 'shared', 'share']
const ELECTRON = /^(electron|electron-updater|@electron-toolkit\/.+)$/
const VI_MOCK = /\bvi\s*\.\s*(mock|hoisted)\s*[(<]/
// Marks a directory as this script's output, which a later run may delete.
const MARKER = '.hml-tests-bundle'

function parseArgs(argv) {
  const args = { hml: path.join(homedir(), 'Documents', 'GitHub', 'hml'), out: null }
  for (let i = 0; i < argv.length; i++) {
    const a = argv[i]
    if (a === '--hml') args.hml = argv[++i]
    else if (a === '--out') args.out = argv[++i]
    else usage(`unknown argument: ${a}`)
  }
  if (!args.out) usage('--out is required')
  if (!args.hml) usage('--hml needs a directory')
  // The real path: esbuild reports real paths, and files' __dirname is relative to this.
  args.hml = realpathSync(path.resolve(args.hml))
  args.out = path.resolve(args.out)
  return args
}

function usage(msg) {
  console.error(`bundle.mjs: ${msg}\nusage: node bundle.mjs [--hml <dir>] --out <dir>`)
  process.exit(2)
}

function findTests(hml) {
  const found = []
  const walk = (dir) => {
    let entries
    try {
      entries = readdirSync(dir, { withFileTypes: true })
    } catch (e) {
      if (e.code === 'ENOENT') return
      throw e
    }
    for (const e of entries) {
      const p = path.join(dir, e.name)
      if (e.isDirectory()) walk(p)
      else if (e.isFile() && e.name.endsWith('.test.ts')) found.push(p)
    }
  }
  for (const d of TEST_DIRS) walk(path.join(hml, 'tests', d))
  return found.map((p) => toPosix(path.relative(hml, p))).sort()
}

const toPosix = (p) => p.split(path.sep).join('/')

// esbuild plugin: `vitest` -> the shim; electron packages external (the metafile records them);
// `__dirname`/`__filename` defined for files under the HML checkout.
function hmlPlugin(hml) {
  return {
    name: 'hml-tests',
    setup(build) {
      build.onResolve({ filter: /^vitest$/ }, () => ({ path: SHIM }))
      build.onResolve({ filter: /^(electron|electron-updater|@electron-toolkit\/.*)$/ }, (a) => ({
        path: a.path,
        external: true
      }))
      // `__dirname`/`__filename` for any HML file or HML dependency that uses them (vitest loads
      // tests through vite and dependencies natively, so both have them).
      build.onLoad({ filter: /\.[cm]?[jt]sx?$/ }, (a) => {
        const rel = toPosix(path.relative(hml, a.path))
        if (rel.startsWith('../') || path.isAbsolute(rel)) return undefined
        let src = readFileSync(a.path, 'utf8')
        if (!/\b__(dirname|filename)\b/.test(src)) return undefined
        const decl =
          `var __dirname = __hmlResolve(${JSON.stringify(path.posix.dirname(rel))}), ` +
          `__filename = __hmlResolve(${JSON.stringify(rel)});\n`
        const hashbang = src.startsWith('#!') ? src.slice(0, src.indexOf('\n') + 1) : ''
        src = hashbang + decl + src.slice(hashbang.length)
        return { contents: src, loader: loaderFor(a.path) }
      })
    }
  }
}

function loaderFor(file) {
  const ext = path.extname(file)
  if (ext === '.tsx') return 'tsx'
  if (ext === '.jsx') return 'jsx'
  if (ext === '.ts' || ext === '.mts' || ext === '.cts') return 'ts'
  return 'js'
}

function electronImports(metafile) {
  const hits = new Set()
  for (const [file, input] of Object.entries(metafile.inputs)) {
    for (const imp of input.imports) {
      if (imp.external && ELECTRON.test(imp.path)) hits.add(`${imp.path} (from ${file})`)
    }
  }
  return [...hits].sort()
}

// Empties `out`, refusing if it is a non-empty directory that a previous run didn't write.
function clearOut(out) {
  if (existsSync(out)) {
    const entries = readdirSync(out)
    if (entries.length > 0 && !entries.includes(MARKER)) {
      console.error(
        `bundle.mjs: refusing to delete ${out}: it is not empty and has no ${MARKER} from a ` +
          'previous run. Pass an empty or new directory as --out.'
      )
      process.exit(2)
    }
  }
  rmSync(out, { recursive: true, force: true })
  mkdirSync(out, { recursive: true })
}

async function main() {
  const { hml, out } = parseArgs(process.argv.slice(2))
  const tests = findTests(hml)
  if (tests.length === 0) {
    console.error(`bundle.mjs: no tests found under ${hml}/tests/{${TEST_DIRS.join(',')}}`)
    process.exit(1)
  }
  clearOut(out)
  writeFileSync(path.join(out, MARKER), 'Output of tools/hml-tests/bundle.mjs; the next run deletes this directory.\n')

  const manifest = []
  for (const test of tests) {
    const bundle = test.replace(/^tests\//, '').replace(/\.ts$/, '.mjs')
    const result = await esbuild.build({
      entryPoints: [path.join(hml, test)],
      outfile: path.join(out, bundle),
      absWorkingDir: hml,
      bundle: true,
      platform: 'node',
      format: 'esm',
      target: 'es2022',
      // Prefer packages' ESM builds; their CJS builds may `require()` built-ins, which an ESM
      // bundle can't do.
      mainFields: ['module', 'main'],
      external: ['node:*'],
      plugins: [hmlPlugin(hml)],
      metafile: true,
      logLevel: 'error',
      legalComments: 'none',
      // Bundled CommonJS code (@sinonjs/fake-timers among it) calls require('util') and the like,
      // which an ESM bundle only has through createRequire.
      banner: {
        js:
          "import { createRequire as __hmlCreateRequire } from 'node:module';" +
          "import { resolve as __hmlResolve } from 'node:path';" +
          'const require = __hmlCreateRequire(import.meta.url);'
      },
      // The shim runs the collected tests once the test file's top level has finished.
      footer: { js: 'globalThis.__rustronVitestShimRun?.();' }
    })
    const source = readFileSync(path.join(hml, test), 'utf8')
    const electron = electronImports(result.metafile)
    let status = 'ok'
    let reason = ''
    if (VI_MOCK.test(source)) {
      status = 'vi.mock'
      reason = `calls vi.${source.match(VI_MOCK)[1]}`
    } else if (electron.length > 0) {
      status = 'electron'
      reason = `imports ${electron.join(', ')}`
    }
    manifest.push({ test, bundle, status, reason })
  }
  writeFileSync(path.join(out, 'manifest.json'), JSON.stringify(manifest, null, 2) + '\n')

  const count = (s) => manifest.filter((m) => m.status === s).length
  console.log(
    `bundled ${manifest.length} tests into ${out}: ` +
      `${count('ok')} ok, ${count('electron')} electron, ${count('vi.mock')} vi.mock`
  )
}

await main()
