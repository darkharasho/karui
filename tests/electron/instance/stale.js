// karui-only: a leftover file at KarUI's lock path does not block the lock, or delay it
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { app } = require('electron');

const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'karui-stale-'));
app.setPath('userData', dir);
// Linux: a plain file where a socket was. Windows: `<port> <token> <pid> <creation time>` of a
// holder that no longer runs.
const leftover = process.platform === 'win32' ? '1 deadbeef 4294967 1' : '';
fs.writeFileSync(path.join(dir, 'KaruiSingleton'), leftover);
const start = Date.now();
console.log('lock:', app.requestSingleInstanceLock());
console.log('fast:', Date.now() - start < 500);
app.exit(0);
