#!/usr/bin/env node
// Runs Node's own tests (a subset of test/parallel from the Node version in NODE_VERSION) on a
// runtime and prints a table of results.
//
//   node tests/node-parallel/run.mjs --runtime <path> [--all-candidates] [--filter <substring>]
//                                    [--jobs <n>] [--timeout <ms>] [--json <file>]
//
// Each file in list.txt runs as `<runtime> parallel/<file>` with this directory as the cwd and
// TEST_SERIAL_ID set to the worker's number (common/tmpdir.js uses it, so parallel workers never
// share a temp dir). A file passes if it exits 0 within the timeout. Exits 1 if any file fails.
//
// --all-candidates runs every test file in parallel/ instead of list.txt, and prints why each
// failure happened where it can tell (a common/ helper the shim lacks, --expose-internals).
// --jobs defaults to 4. --timeout (default 60000 ms) kills a file that hangs.
//
// A test's `// Flags:` line is not passed on: karui-node takes no Node options. (Two listed
// files, test-buffer-zero-fill-cli.js and test-process-emitwarning.js, fail under `node` without
// their flags; Rustron passes them as Node does with the flags.)

import { spawn } from 'node:child_process';
import { readdirSync, readFileSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const root = path.dirname(fileURLToPath(import.meta.url));

// Built-in for each file-name prefix, and the number of listed files each must reach.
const builtins = [
  ['path', 'test-path', 20],
  ['url', 'test-url-', 5],
  ['events', 'test-event-emitter-', 20],
  ['util', 'test-util-', 5],
  ['buffer', 'test-buffer-', 20],
  ['fs', 'test-fs-', 20],
  ['crypto', 'test-crypto-', 5],
  ['child_process', 'test-child-process-', 5],
  ['zlib', 'test-zlib-', 5],
  ['net', 'test-net-', 5],
  ['http', 'test-http-server', 5],
  ['timers', 'test-timers-', 20],
  ['process', 'test-process-', 5],
];

function builtinOf(file) {
  const hit = builtins.find(([, prefix]) => file.startsWith(prefix));
  return hit ? hit[0] : 'other';
}

function parseArgs(argv) {
  const args = { runtime: null, all: false, filter: null, jobs: 4, timeout: 60000, json: null };
  for (let i = 0; i < argv.length; i++) {
    const a = argv[i];
    if (a === '--runtime') args.runtime = argv[++i];
    else if (a === '--all-candidates') args.all = true;
    else if (a === '--filter') args.filter = argv[++i];
    else if (a === '--jobs') args.jobs = Number(argv[++i]);
    else if (a === '--timeout') args.timeout = Number(argv[++i]);
    else if (a === '--json') args.json = argv[++i];
    else usage(`unknown argument: ${a}`);
  }
  if (!args.runtime) usage('--runtime is required');
  if (!(args.jobs >= 1)) usage('--jobs must be at least 1');
  // A path (not a bare command such as `node`) is resolved now, since the cwd changes.
  if (args.runtime.includes('/') || args.runtime.includes('\\')) args.runtime = path.resolve(args.runtime);
  return args;
}

function usage(msg) {
  console.error(`run.mjs: ${msg}\nusage: node run.mjs --runtime <path> [--all-candidates] ` +
                '[--filter <s>] [--jobs <n>] [--timeout <ms>] [--json <file>]');
  process.exit(2);
}

function readList(name) {
  return readFileSync(path.join(root, name), 'utf8')
    .split(/\r?\n/)
    .map((line) => line.replace(/#.*/, '').trim())
    .filter(Boolean);
}

function selectFiles(args) {
  const files = args.all ?
    readdirSync(path.join(root, 'parallel')).filter((f) => /^test-.*\.m?js$/.test(f)).sort() :
    readList('list.txt');
  return args.filter ? files.filter((f) => f.includes(args.filter)) : files;
}

// A best guess at why a file failed, for sorting failures into excluded.txt or fixes.
function hint(file, out) {
  const source = readFileSync(path.join(root, 'parallel', file), 'utf8');
  if (/^\/\/ Flags:.*--expose-internals/m.test(source) || /internalBinding\(/.test(source)) return 'internals';
  const missing = out.match(/rustron common shim: missing helper ([A-Za-z_][\w.]*)/);
  if (missing) return `common: ${missing[1]}`;
  const module = out.match(/Cannot find module '\.\.\/common\/([^']+)'|\.\.\/common\/([\w.]+)/);
  if (module && /find|resolve|not found/i.test(out)) return `common: ${module[1] || module[2]}`;
  const flags = source.match(/^\/\/ Flags: (.*)$/m);
  if (flags) return `flags: ${flags[1].trim()}`;
  return '';
}

function runFile(args, file, worker) {
  return new Promise((resolve) => {
    const start = Date.now();
    const child = spawn(args.runtime, [path.join('parallel', file)], {
      cwd: root,
      env: { ...process.env, TEST_SERIAL_ID: String(worker) },
      stdio: ['ignore', 'pipe', 'pipe'],
    });
    let out = '';
    let timedOut = false;
    child.stdout.setEncoding('utf8').on('data', (d) => (out += d));
    child.stderr.setEncoding('utf8').on('data', (d) => (out += d));
    const timer = setTimeout(() => {
      timedOut = true;
      child.kill('SIGKILL');
    }, args.timeout);
    const finish = (code, signal, spawnError) => {
      clearTimeout(timer);
      const ok = !spawnError && !timedOut && code === 0;
      resolve({
        file,
        builtin: builtinOf(file),
        ok,
        code,
        signal,
        timedOut,
        ms: Date.now() - start,
        out: spawnError ? String(spawnError) : out,
      });
    };
    child.on('error', (e) => finish(null, null, e));
    child.on('close', (code, signal) => finish(code, signal, null));
  });
}

async function runAll(args, files) {
  const results = [];
  let next = 0;
  async function worker(id) {
    while (next < files.length) {
      const file = files[next++];
      const r = await runFile(args, file, id);
      r.hint = r.ok ? '' : hint(file, r.out);
      const why = r.timedOut ? 'timeout' : r.signal ? `signal ${r.signal}` : `exit ${r.code}`;
      console.log(r.ok ? `ok    ${file}` : `FAIL  ${file}  (${why}${r.hint ? `; ${r.hint}` : ''})`);
      results.push(r);
    }
  }
  await Promise.all(Array.from({ length: Math.min(args.jobs, files.length) }, (_, i) => worker(i)));
  return results.sort((a, b) => (a.file < b.file ? -1 : 1));
}

const args = parseArgs(process.argv.slice(2));
const files = selectFiles(args);
if (files.length === 0) {
  console.error('run.mjs: no test files selected');
  process.exit(1);
}

const results = await runAll(args, files);
const failed = results.filter((r) => !r.ok);

if (!args.all) {
  for (const r of failed) {
    console.log(`\n--- ${r.file} ---\n${r.out.trimEnd().split('\n').slice(-40).join('\n')}`);
  }
}

console.log('\nbuilt-in        passed  bar');
for (const [name, , bar] of builtins) {
  const mine = results.filter((r) => r.builtin === name);
  const passed = mine.filter((r) => r.ok).length;
  console.log(`${name.padEnd(15)} ${String(passed).padStart(3)}/${String(mine.length).padEnd(3)} ` +
              `${String(bar).padStart(3)}${passed < bar ? '  (below bar)' : ''}`);
}
console.log(`\n${results.length - failed.length} passed, ${failed.length} failed`);

if (args.json) writeFileSync(args.json, JSON.stringify(results, null, 2));
process.exit(failed.length ? 1 : 0);
