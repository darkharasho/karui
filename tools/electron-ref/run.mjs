#!/usr/bin/env node
// Regenerates tests/electron/**/<name>.out with a real Electron (the reference is 44.8.0).
//
//   node tools/electron-ref/run.mjs --electron <path to electron> [--case <area>/<name>]... [--check]
//
// Each case is a main-process script, run as `electron --no-sandbox <case>.js` from its own
// directory. Its stdout becomes the `.out` file (CRLF folded to LF). The exit code and stderr are
// printed so they can be compared with the case's `// exit:` header. With --check nothing is
// written and a differing output is a failure. Needs a display (or --ozone-platform=headless).
import { spawnSync } from 'node:child_process';
import { existsSync, readdirSync, readFileSync, statSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../../tests/electron');
const argv = process.argv.slice(2);
let electron;
let check = false;
const only = [];
const extra = [];
for (let i = 0; i < argv.length; i++) {
  if (argv[i] === '--electron') electron = argv[++i];
  else if (argv[i] === '--case') only.push(argv[++i]);
  else if (argv[i] === '--check') check = true;
  else if (argv[i] === '--ozone-platform=headless') extra.push(argv[i]);
  else throw new Error(`unknown argument ${argv[i]}`);
}
if (!electron) {
  console.error('usage: run.mjs --electron <electron binary> [--case <area>/<name>]... [--check]');
  process.exit(2);
}

function cases() {
  const found = [];
  for (const area of readdirSync(root).sort()) {
    const dir = path.join(root, area);
    if (!statSync(dir).isDirectory()) continue;
    for (const file of readdirSync(dir).sort()) {
      if (!file.endsWith('.js') || file.startsWith('_')) continue;
      if (/\.(preload|page|child)\.js$/.test(file)) continue;
      found.push(`${area}/${file.slice(0, -3)}`);
    }
  }
  return found;
}

function header(source, key) {
  const values = [];
  for (const line of source.split('\n')) {
    const m = /^\/\/\s*(.*)$/.exec(line.trim());
    if (!m) break;
    if (m[1].startsWith(`${key}:`)) values.push(m[1].slice(key.length + 1).trim());
    else if (m[1] === key) values.push('');
  }
  return values;
}

let failed = 0;
for (const name of only.length ? only : cases()) {
  const file = path.join(root, `${name}.js`);
  const source = readFileSync(file, 'utf8');
  if (header(source, 'karui-only').length) {
    console.log(`skip  ${name} (karui-only)`);
    continue;
  }
  // `// app-dir: <dir>` runs the app in that directory (relative to the case) as `electron <dir>`.
  const appDir = header(source, 'app-dir')[0];
  const target = appDir ? path.join(path.dirname(file), appDir) : file;
  // `// args: a b` passes those arguments after the app.
  const appArgs = header(source, 'args')[0]?.split(/\s+/) ?? [];
  const run = spawnSync(electron, ['--no-sandbox', ...extra, target, ...appArgs], {
    cwd: path.dirname(file),
    encoding: 'utf8',
    timeout: 60_000,
    env: { ...process.env, ELECTRON_DISABLE_SECURITY_WARNINGS: '1' },
  });
  const stdout = (run.stdout ?? '').replace(/\r\n/g, '\n');
  const wantExit = Number(header(source, 'exit')[0] ?? 0);
  const out = file.replace(/\.js$/, '.out');
  console.log(`${run.status === wantExit ? 'ok   ' : 'EXIT '} ${name} exit=${run.status}${run.signal ? ` signal=${run.signal}` : ''} (header ${wantExit})`);
  const stderr = (run.stderr ?? '').split('\n').filter((l) => l && !/dbus|gpu|vaapi|viz_main|ERROR:|WARNING:/i.test(l));
  if (stderr.length) console.log(`      stderr: ${stderr.slice(0, 5).join(' | ')}`);
  if (run.status !== wantExit) failed++;
  if (check) {
    if (!existsSync(out) || readFileSync(out, 'utf8') !== stdout) {
      console.log(`DIFF  ${name}`);
      failed++;
    }
  } else {
    writeFileSync(out, stdout);
  }
}
process.exit(failed ? 1 : 0);
