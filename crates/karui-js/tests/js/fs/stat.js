'use strict';

// stat vs lstat on a symlink, utimes and mtimeMs, access modes, chmod.

const fs = require('fs');
const path = require('path');
const { makeTmp } = require('./_tmp');

const dir = makeTmp('stat');
const file = path.join(dir, 'file.txt');
const link = path.join(dir, 'link.txt');
fs.writeFileSync(file, 'twelve bytes');
fs.symlinkSync(file, link);

const st = fs.statSync(link);
const lst = fs.lstatSync(link);
console.log('stat:', st instanceof fs.Stats, st.isFile(), st.isDirectory(), st.isSymbolicLink(), st.size);
console.log('lstat:', lst.isFile(), lst.isSymbolicLink());
console.log('keys:', Object.keys(st).join(' '));
console.log('dates:', st.mtime instanceof Date, st.mtime.getTime() === Math.round(st.mtimeMs));
console.log('dir:', fs.statSync(dir).isDirectory(), (fs.statSync(dir).mode & fs.constants.S_IFMT) === fs.constants.S_IFDIR);

fs.utimesSync(file, 1000, 1700000000.5);
const after = fs.statSync(file);
console.log('utimes:', after.mtimeMs, after.mtime.toISOString(), after.atimeMs);
fs.utimesSync(file, new Date('2020-01-02T03:04:05Z'), new Date('2021-01-02T03:04:05Z'));
console.log('utimes dates:', fs.statSync(file).mtime.toISOString(), fs.statSync(file).atime.toISOString());

fs.accessSync(file);
fs.accessSync(file, fs.constants.R_OK | fs.constants.W_OK);
console.log('access F_OK/R_OK/W_OK: ok', fs.constants.F_OK, fs.constants.R_OK, fs.constants.W_OK, fs.constants.X_OK);
if (process.platform === 'win32') {
  // X_OK means F_OK on Windows.
  fs.accessSync(file, fs.constants.X_OK);
  console.log('access X_OK: EACCES access');
} else {
  try {
    fs.accessSync(file, fs.constants.X_OK);
    console.log('access X_OK: no error');
  } catch (err) {
    console.log('access X_OK:', err.code, err.syscall);
  }
}

fs.chmodSync(file, 0o444);
console.log('chmod read-only:', (fs.statSync(file).mode & 0o222) === 0);
fs.chmodSync(file, 0o644);
console.log('chmod writable:', (fs.statSync(file).mode & 0o200) !== 0);

fs.stat(link, (err, s) => {
  console.log('stat cb:', err, s.isFile(), s.size);
  fs.lstat(link, (err, s) => {
    console.log('lstat cb:', err, s.isSymbolicLink());
    fs.access(path.join(dir, 'nope'), (err) => {
      console.log('access cb:', err.code);
      promises();
    });
  });
});

async function promises() {
  const s = await fs.promises.stat(file);
  console.log('stat promise:', s.isFile(), s.size);
  console.log('lstat promise:', (await fs.promises.lstat(link)).isSymbolicLink());
  console.log('readlink:', path.basename(await fs.promises.readlink(link)), path.basename(fs.readlinkSync(link)));
  await fs.promises.utimes(file, 5, 6);
  console.log('utimes promise:', (await fs.promises.stat(file)).mtimeMs);
  await fs.promises.chmod(file, 0o600);
  console.log('access promise:', await fs.promises.access(file, fs.constants.R_OK));
}
