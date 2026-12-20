// A missing program, kill(), stdin, and a batch file through the shell. Each case starts when the
// one before it has closed, so the output is in a fixed order.
const { spawn } = require('child_process');
const fs = require('fs');
const os = require('os');
const path = require('path');

function missingProgram(next) {
  const child = spawn('definitely-not-a-program-xyz', ['arg']);
  console.log('missing: pid', child.pid);
  child.on('spawn', () => console.log('missing: spawn (unexpected)'));
  child.on('error', (err) => {
    console.log('missing: error', err.code, err.syscall, err.path, err.spawnargs);
  });
  child.on('close', () => {
    console.log('missing: close');
    next();
  });
}

function kill(next) {
  const child = spawn(process.execPath, ['-e', 'setTimeout(() => {}, 10000)']);
  child.on('spawn', () => {
    console.log('kill: returns', child.kill('SIGTERM'), child.killed);
  });
  child.on('exit', (code, signal) => console.log('kill: exit', code, signal));
  child.on('close', (code, signal) => {
    console.log('kill: close', code, signal, child.exitCode, child.signalCode);
    console.log('kill: again', child.kill());
    next();
  });
}

function stdin(next) {
  const child = spawn(process.execPath, ['-e', 'process.stdout.write(require("fs").readFileSync(0))']);
  let out = '';
  child.stdout.on('data', (chunk) => (out += chunk));
  child.stdin.write('hello ');
  child.stdin.end('world');
  child.on('close', (code) => {
    console.log('stdin: echoed', JSON.stringify(out), code);
    next();
  });
}

// A batch file on Windows and a shell script on POSIX, each run with `shell: true`.
function shellScript(next) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'rustron-cp-'));
  let file;
  if (process.platform === 'win32') {
    file = path.join(dir, 'say hi.cmd');
    fs.writeFileSync(file, '@echo off\r\necho script-ok %1\r\n');
  } else {
    file = path.join(dir, 'say hi.sh');
    fs.writeFileSync(file, 'echo script-ok "$1"\n');
    fs.chmodSync(file, 0o755);
  }
  const child = spawn(`"${file}"`, ['arg'], { shell: true });
  let out = '';
  child.stdout.on('data', (chunk) => (out += chunk));
  child.on('close', (code) => {
    console.log('shell: output', JSON.stringify(out.trim()), code);
    fs.rmSync(dir, { recursive: true });
    next();
  });
}

missingProgram(() => kill(() => stdin(() => shellScript(() => console.log('done')))));
