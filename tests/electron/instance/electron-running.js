// karui-only: the app does not get the lock while it runs on Electron in the same folder
// linux-only: Electron's lock is a file of another kind on Windows
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { spawn } = require('node:child_process');
const { app } = require('electron');

const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'karui-electron-running-'));
app.setPath('userData', dir);
const child = spawn(process.execPath, [path.join(__dirname, 'electron-running.child.js'), dir]);
child.stdout.once('data', () => {
  console.log('while Electron runs:', app.requestSingleInstanceLock(), app.hasSingleInstanceLock());
  child.kill('SIGKILL');
});
child.on('close', () => {
  console.log('its files left behind:', fs.readdirSync(dir).join(' '));
  console.log('after it was killed:', app.requestSingleInstanceLock());
  app.releaseSingleInstanceLock();
  console.log('after release:', fs.readdirSync(dir).join(' ') || 'nothing');
  // The number is another process's now, one that runs.
  fs.symlinkSync(`${os.hostname()}-${process.pid}`, path.join(dir, 'SingletonLock'));
  console.log('its pid reused:', app.requestSingleInstanceLock());
  app.exit(0);
});
