'use strict';

// FileHandle (fs.promises.open) and the fd forms: open, read, write, close.

const fs = require('fs');
const path = require('path');
const { makeTmp } = require('./_tmp');

const dir = makeTmp('filehandle');
const file = path.join(dir, 'fh.txt');

(async () => {
  const fh = await fs.promises.open(file, 'w+');
  console.log('fd:', typeof fh.fd, fh.fd > 2);
  const written = await fh.write('hello world');
  console.log('write:', written.bytesWritten, written.buffer);
  const appended = await fh.write(Buffer.from('W'));
  console.log('write Buffer:', appended.bytesWritten, Buffer.isBuffer(appended.buffer));
  console.log('positional write:', (await fh.write(Buffer.from('W'), 0, 1, 6)).bytesWritten);
  const buf = Buffer.alloc(10, '.');
  const { bytesRead, buffer } = await fh.read(buf, 2, 5, 6);
  console.log('read:', bytesRead, buffer === buf, buf.toString());
  const tail = await fh.read({ buffer: Buffer.alloc(4), position: 8 });
  console.log('read options:', tail.bytesRead, tail.buffer.toString('utf8', 0, tail.bytesRead));
  console.log('stat:', (await fh.stat()).size);
  console.log('readFile:', await fh.readFile({ encoding: 'utf8' }));
  await fh.truncate(5);
  // Windows has only the read-only attribute, so 0o666 or 0o444 there.
  const isReadOnly = () => (fs.statSync(file).mode & 0o222) === 0;
  console.log('chmod:', await fh.chmod(0o444), isReadOnly());
  console.log('chmod, as text:', await fh.chmod('644'), isReadOnly());
  await fh.chmod('9').catch((err) => console.log('chmod, no mode:', err.code));
  console.log('close:', await fh.close(), fh.fd);
  await fh.chmod(0o644).catch((err) => console.log('chmod, closed:', err.code, err.syscall));
  console.log('content:', fs.readFileSync(file, 'utf8'));

  fs.open(file, 'r+', (err, fd) => {
    console.log('open cb:', err, typeof fd);
    const b = Buffer.alloc(5);
    fs.read(fd, b, 0, 5, 0, (err, n, out) => {
      console.log('read cb:', err, n, out === b, b.toString());
      fs.write(fd, 'XY', 1, (err, n, str) => {
        console.log('write cb:', err, n, str);
        fs.close(fd, (err) => {
          console.log('close cb:', err, fs.readFileSync(file, 'utf8'));
          sync();
        });
      });
    });
  });
})();

function sync() {
  const fd = fs.openSync(file, 'a+');
  console.log('writeSync:', fs.writeSync(fd, '!!'));
  const b = Buffer.alloc(7);
  console.log('readSync:', fs.readSync(fd, b, 0, 7, 0), b.toString());
  console.log('fstatSync:', fs.fstatSync(fd).size);
  console.log('fchmodSync:', fs.fchmodSync(fd, 0o444), (fs.fstatSync(fd).mode & 0o222) === 0);
  fs.fchmodSync(fd, 0o644);
  fs.closeSync(fd);
  try {
    fs.closeSync(fd);
  } catch (err) {
    console.log('closeSync twice:', err.code, err.syscall);
  }
  try {
    fs.fchmodSync(fd, 0o644);
  } catch (err) {
    console.log('fchmodSync closed:', err.code, err.syscall);
  }
  try {
    fs.openSync(path.join(dir, 'nope', 'x'), 'r');
  } catch (err) {
    console.log('openSync missing:', err.code, err.syscall);
  }
}
