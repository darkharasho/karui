'use strict';
// A symlink to a target longer than Windows' MAX_PATH (260) works, as in Node.
// (Node's test-fs-symlink-longpath.js.)
const fs = require('fs');
const path = require('path');
const { makeTmp, scrub } = require('./_tmp');

const dir = makeTmp('longlink');
const longPath = path.join(dir, ...Array(30).fill('1234567890'));
fs.mkdirSync(longPath, { recursive: true });
const targetDir = path.join(longPath, 'target-directory');
fs.mkdirSync(targetDir);
const targetFile = path.join(longPath, 'target-file');
fs.writeFileSync(targetFile, 'data');

fs.symlinkSync(targetDir, path.join(dir, 'new-directory'), 'dir');
fs.symlinkSync(targetFile, path.join(dir, 'new-file'));
console.log(fs.existsSync(path.join(dir, 'new-directory')), fs.readFileSync(path.join(dir, 'new-file'), 'utf8'));
console.log(scrub(fs.readlinkSync(path.join(dir, 'new-file')), dir).length);
fs.symlink(targetFile, path.join(dir, 'new-file-2'), (err) => {
  console.log('callback', err, fs.existsSync(path.join(dir, 'new-file-2')));
});
