// The first instance takes the lock; a second one (a child process) gets false, and the first
// sees `second-instance` with the child's argv.
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { spawn } = require('node:child_process');
const { app } = require('electron');

const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'rustron-lock-'));
app.setPath('userData', dir);
console.log('lock:', app.requestSingleInstanceLock({ from: 'first' }));
console.log('hasSingleInstanceLock:', app.hasSingleInstanceLock());

let secondInstance = null;
app.on('second-instance', (event, argv, workingDirectory, additionalData) => {
  secondInstance = `${argv[argv.length - 1]} ${typeof workingDirectory} ${JSON.stringify(additionalData)}`;
});
app.whenReady().then(() => {
  // Under Electron the child needs the same flag the runner passes.
  const flags = process.versions.chrome ? ['--no-sandbox'] : [];
  const child = spawn(process.execPath, [...flags, path.join(__dirname, 'lock.child.js'), 'nxm://test/1'], {
    env: { ...process.env, RUSTRON_LOCK_TEST_DIR: dir },
  });
  let output = '';
  child.stdout.on('data', (chunk) => {
    output += chunk;
  });
  child.on('close', (code) => {
    process.stdout.write(output);
    console.log('second-instance:', secondInstance);
    console.log('child exit:', code);
    app.releaseSingleInstanceLock();
    console.log('hasSingleInstanceLock after release:', app.hasSingleInstanceLock());
    app.exit(0);
  });
});
