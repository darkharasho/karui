'use strict';
// readdir of a file is ENOTDIR on every platform, as libuv reports it (on Windows too).
// (Node's test-fs-readdir.js.)
const fs = require('fs');

try {
  fs.readdirSync(__filename);
} catch (e) {
  console.log('sync', e.code, e.syscall);
}
fs.readdir(__filename, (e) => {
  console.log('callback', e.code, e.syscall);
  fs.promises.readdir(__filename).catch((e) => console.log('promise', e.code, e.syscall));
});
