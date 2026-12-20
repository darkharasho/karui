'use strict';

// Non-ASCII directory and file names through writeFile, readdir, realpath and rename.

const fs = require('fs');
const path = require('path');
const { makeTmp } = require('./_tmp');

const dir = makeTmp('unicode');
const nested = path.join(dir, 'é', '日本 dir');
fs.mkdirSync(nested, { recursive: true });
const file = path.join(nested, 'naïve.txt');
fs.writeFileSync(file, 'ünïcödé 日本');

console.log('readdir:', fs.readdirSync(path.join(dir, 'é')), fs.readdirSync(nested));
console.log('read:', fs.readFileSync(file, 'utf8'));
// realpathSync and fs.realpath walk the path with lstat, keeping its spelling (on Windows an 8.3
// short name such as RUNNER~1 in the temp dir stays); realpathSync.native and fs.promises.realpath
// ask the OS, which gives the long names. Each pair is compared within itself.
const rel = (from, to) => path.relative(from, to).split(path.sep).join('/');
const real = fs.realpathSync(file);
console.log('realpath:', rel(fs.realpathSync(dir), real));
const native = fs.realpathSync.native(file);
console.log('realpath native:', rel(fs.realpathSync.native(dir), native));
fs.realpath(file, (err, cbReal) => {
  console.log('realpath cb:', err, cbReal === real);
  fs.promises.realpath(file).then((pReal) => {
    console.log('realpath promise:', pReal === native);
    const renamed = path.join(nested, 'café ☕.txt');
    fs.renameSync(file, renamed);
    console.log('rename:', fs.readdirSync(nested), fs.existsSync(file), fs.readFileSync(renamed, 'utf8'));
    fs.rename(renamed, file, (err) => {
      console.log('rename cb:', err, fs.readdirSync(nested));
      console.log('stat:', fs.statSync(file).size);
    });
  });
});
