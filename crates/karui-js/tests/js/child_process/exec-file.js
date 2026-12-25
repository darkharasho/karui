// execFile (callback and promisified), exec through the shell, execFileSync and spawnSync, and
// the encoding, maxBuffer and timeout options. Each case starts when the one before it ends.
const { execFile, execFileSync, exec, execSync, spawnSync } = require('child_process');
const { promisify } = require('util');

const node = process.execPath;

function syncCases() {
  console.log('execFileSync', JSON.stringify(execFileSync(node, ['-e', 'process.stdout.write("sync")'], { encoding: 'utf8' })));
  try {
    execFileSync(node, ['-e', 'process.stdout.write("o"); process.stderr.write("bad"); process.exit(2)'], { stdio: 'pipe' });
  } catch (err) {
    console.log('threw', err instanceof Error, err.status, err.signal, String(err.stdout), String(err.stderr));
    console.log('message', err.message.startsWith('Command failed: '), err.message.endsWith('\nbad'));
  }
  const ret = spawnSync(node, ['-e', 'process.stdout.write("x"); process.stderr.write("y"); process.exit(4)']);
  console.log('spawnSync', ret.status, ret.signal, Buffer.isBuffer(ret.stdout), String(ret.stdout), String(ret.stderr),
    ret.output.length, ret.output[0], typeof ret.pid, ret.error);
  const missing = spawnSync('definitely-not-a-program-xyz');
  console.log('spawnSync missing', missing.error.code, missing.error.syscall, missing.status, missing.stdout);
  const timedOut = spawnSync(node, ['-e', 'setTimeout(() => {}, 10000)'], { timeout: 200 });
  console.log('spawnSync timeout', timedOut.status, timedOut.signal, timedOut.error.code);
  // The child exits at once, but a grandchild it started in the background still holds its
  // stdout: the timeout stays in force until the pipes close, as in Node. The grandchild lives
  // 10s and the timeout is 1.5s, so a slow shell start on a loaded machine still finishes (and
  // prints) before the timeout; the elapsed-time check only has to tell 1.5s from 10s.
  const started = Date.now();
  const held = process.platform === 'win32'
    ? spawnSync('cmd.exe', ['/d', '/c', 'start /b ping -n 11 127.0.0.1 >nul & echo hi'], { timeout: 1500 })
    : spawnSync('/bin/sh', ['-c', 'sleep 10 & echo hi'], { timeout: 1500 });
  console.log('spawnSync grandchild', held.status, held.signal, held.error && held.error.code,
    JSON.stringify(String(held.stdout).trim()), Date.now() - started < 8000);
  console.log('execSync', JSON.stringify(String(execSync(`"${node}" -e "console.log(6 * 7)"`))));
}

(async () => {
  const { stdout, stderr } = await promisify(execFile)(node, ['-e', 'process.stdout.write("out"); process.stderr.write("err")']);
  console.log('promisify', JSON.stringify({ stdout, stderr }));

  try {
    await promisify(execFile)(node, ['-e', 'process.stdout.write("partial"); process.exit(3)']);
  } catch (err) {
    console.log('promisify rejects', err.code, err.killed, err.signal, JSON.stringify(err.stdout), JSON.stringify(err.stderr));
  }

  await new Promise((resolve) => {
    execFile(node, ['-e', 'process.stdout.write(Buffer.from([1, 2, 3]))'], { encoding: 'buffer' }, (err, out, errOut) => {
      console.log('buffer', err, Buffer.isBuffer(out), [...out], errOut.length);
      resolve();
    });
  });

  await new Promise((resolve) => {
    execFile(node, ['-e', 'process.stdout.write("x".repeat(100))'], { maxBuffer: 10 }, (err, out) => {
      console.log('maxBuffer', err.code, err.message, JSON.stringify(out));
      resolve();
    });
  });

  await new Promise((resolve) => {
    const child = execFile(node, ['-e', 'setTimeout(() => {}, 10000)'], { timeout: 100 }, (err) => {
      console.log('timeout', err.killed, err.code, err.signal, child.killed);
      resolve();
    });
  });

  await new Promise((resolve) => {
    exec(`"${node}" -e "console.log(1 + 1)"`, (err, out, errOut) => {
      console.log('exec', err, JSON.stringify(out), JSON.stringify(errOut));
      resolve();
    });
  });

  const viaShell = await promisify(exec)(`"${node}" -e "process.stdout.write('shell')"`);
  console.log('exec promisified', JSON.stringify(viaShell));

  syncCases();
})();
