// Stands in for the app running on Electron in the folder argv names: its lock is a symlink to
// `<host>-<pid>`, and another names the socket it listens on, in a folder of its own.
const fs = require('node:fs');
const net = require('node:net');
const os = require('node:os');
const path = require('node:path');

const userData = process.argv[process.argv.length - 1];
const socket = path.join(fs.mkdtempSync(path.join(os.tmpdir(), 'karui scoped-')), 'SingletonSocket');
net.createServer().listen(socket, () => {
  fs.symlinkSync(socket, path.join(userData, 'SingletonSocket'));
  fs.symlinkSync(`${os.hostname()}-${process.pid}`, path.join(userData, 'SingletonLock'));
  console.log('listening');
});
