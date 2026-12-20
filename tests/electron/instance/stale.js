// rustron-only: a leftover socket file at Rustron's lock path (Linux) does not block the lock
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { app } = require('electron');

const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'rustron-stale-'));
app.setPath('userData', dir);
// Linux: a plain file where a socket was; Windows: a port nobody listens on.
fs.writeFileSync(path.join(dir, 'RustronSingleton'), process.platform === 'win32' ? '1 deadbeef' : '');
console.log('lock:', app.requestSingleInstanceLock());
app.exit(0);
