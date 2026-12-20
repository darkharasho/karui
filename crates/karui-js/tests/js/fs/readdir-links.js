'use strict';

// Recursive readdir and a symlink to a directory: the sync and callback forms descend into it
// (names and Dirents alike), fs.promises.readdir does not.

const fs = require('fs');
const path = require('path');
const { makeTmp, scrub } = require('./_tmp');

const dir = makeTmp('readdir-links');
fs.mkdirSync(path.join(dir, 'real', 'sub'), { recursive: true });
fs.writeFileSync(path.join(dir, 'real', 'sub', 'f.txt'), 'f');
fs.mkdirSync(path.join(dir, 'top'));
fs.symlinkSync(path.join(dir, 'real'), path.join(dir, 'top', 'link'), 'dir');

const top = path.join(dir, 'top');
const names = (list) => list.map((n) => scrub(n, dir)).sort().join(' ');
const dirents = (list) =>
  list.map((d) => `${scrub(path.join(d.parentPath, d.name), dir)}:${d.isSymbolicLink() ? 'link' : d.isDirectory() ? 'dir' : 'file'}`).sort().join(' ');

console.log('sync names:', names(fs.readdirSync(top, { recursive: true })));
console.log('sync dirents:', dirents(fs.readdirSync(top, { recursive: true, withFileTypes: true })));
fs.readdir(top, { recursive: true }, (err, list) => {
  console.log('cb names:', err, names(list));
  fs.readdir(top, { recursive: true, withFileTypes: true }, async (err, list) => {
    console.log('cb dirents:', err, dirents(list));
    console.log('promise names:', names(await fs.promises.readdir(top, { recursive: true })));
    console.log('promise dirents:', dirents(await fs.promises.readdir(top, { recursive: true, withFileTypes: true })));
  });
});
