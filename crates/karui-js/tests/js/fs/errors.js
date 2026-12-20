'use strict';

// Node's error shape: code, syscall, path (and dest), and the `CODE: description, syscall 'path'`
// message.

const fs = require('fs');
const path = require('path');
const { makeTmp, scrub } = require('./_tmp');

const dir = makeTmp('errors');
const missing = path.join(dir, 'missing.txt');
const show = (err) =>
  [err.code, err.syscall, typeof err.errno, err.message.split(':')[0], scrub(err.message, dir), scrub(err.path, dir), scrub(err.dest, dir)].join(' | ');

try {
  fs.readFileSync(missing);
} catch (err) {
  console.log('readFileSync:', show(err), err instanceof Error);
}
try {
  fs.renameSync(missing, path.join(dir, 'dest.txt'));
} catch (err) {
  console.log('renameSync:', show(err));
}
try {
  fs.mkdirSync(dir);
} catch (err) {
  console.log('mkdirSync:', show(err));
}
try {
  fs.readdirSync(missing);
} catch (err) {
  console.log('readdirSync:', show(err));
}
try {
  fs.readFileSync(dir);
} catch (err) {
  console.log('readFileSync dir:', err.code, err.syscall, err.path);
}
try {
  fs.readFile(missing);
} catch (err) {
  console.log('no callback:', err.code, err.message);
}
try {
  fs.readFileSync(42.5);
} catch (err) {
  console.log('bad path:', err.code, err.message);
}
console.log('existsSync:', fs.existsSync(missing), fs.existsSync(dir));
console.log('throwIfNoEntry:', fs.statSync(missing, { throwIfNoEntry: false }));

fs.readFile(missing, (err, data) => {
  console.log('readFile cb:', show(err), data);
  fs.rename(missing, path.join(dir, 'dest.txt'), (err) => {
    console.log('rename cb:', show(err));
    fs.promises.mkdir(dir).catch((err) => {
      console.log('mkdir promise:', show(err));
      fs.promises.copyFile(missing, path.join(dir, 'copy.txt')).catch((err) => console.log('copyFile promise:', show(err)));
    });
  });
});
