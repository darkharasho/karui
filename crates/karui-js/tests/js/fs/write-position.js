'use strict';

// Where a write goes: at `position` if that is a non-negative safe integer, else at the
// descriptor's own position. And what a stream does when a write takes only part of its data.

const fs = require('fs');
const fsp = require('fs/promises');
const path = require('path');
const util = require('util');
const { once } = require('events');
const { finished } = require('stream/promises');
const { makeTmp } = require('./_tmp');

const dir = makeTmp('write-position');
const file = path.join(dir, 'file');
// Not below -1: Node refuses those on Windows and takes them as -1 elsewhere, as KarUI does everywhere.
const POSITIONS = [undefined, null, NaN, Infinity, -Infinity, 1.5, -1, 2 ** 53, '1', 1n, {}, -0, 1];
const name = (position) => util.inspect(position);

async function attempt(write) {
  const fd = fs.openSync(file, 'w+');
  fs.writeSync(fd, 'abcd');
  let error = '';
  try {
    await write(fd);
  } catch (err) {
    error = ` ${err.code}`;
  }
  fs.closeSync(fd);
  return fs.readFileSync(file, 'latin1') + error;
}

const viaCallback = (fd, ...args) =>
  new Promise((resolve, reject) => fs.write(fd, ...args, (err) => (err ? reject(err) : resolve())));

async function handles(position, ...args) {
  await fsp.writeFile(file, '');
  const handle = await fsp.open(file, 'w+');
  let error = '';
  try {
    await handle.write('abcd');
    await handle.write(...args, position);
  } catch (err) {
    error = ` ${err.code}`;
  } finally {
    await handle.close();
  }
  return fs.readFileSync(file, 'latin1') + error;
}

// Writes that take at most `most` bytes, as a disk that is nearly full does.
function shortWrites(most) {
  return {
    ...fs,
    write: (fd, buffer, offset, length, position, cb) => fs.write(fd, buffer, offset, Math.min(length, most), position, cb),
    writev: undefined,
  };
}

async function main() {
  const data = Buffer.from('XY');
  for (const position of POSITIONS) {
    console.log(
      name(position),
      '| write', await attempt((fd) => viaCallback(fd, data, 0, 2, position)),
      '| options', await attempt((fd) => viaCallback(fd, data, { position })),
      '| writeSync', await attempt((fd) => fs.writeSync(fd, data, 0, 2, position)),
      '| FileHandle', await handles(position, data, 0, 2),
    );
  }
  for (const position of [undefined, null, NaN, 1.5, -1, 1]) {
    console.log(
      `string at ${name(position)}`,
      '| write', await attempt((fd) => viaCallback(fd, 'XY', position)),
      '| writeSync', await attempt((fd) => fs.writeSync(fd, 'XY', position)),
      '| FileHandle', await handles(position, 'XY'),
    );
  }

  const text = 'The quick brown fox jumps over the lazy dog';
  for (const start of [undefined, 0, 3]) {
    fs.writeFileSync(file, '...');
    const out = fs.createWriteStream(file, { fs: shortWrites(10), start, flags: 'r+' });
    out.write(text);
    out.end('!');
    await finished(out);
    console.log('short writes, start', start, fs.readFileSync(file, 'latin1'), out.bytesWritten);
  }

  // The disk fills up in the middle of a write.
  let room = 25;
  const full = fs.createWriteStream(file, {
    fs: {
      ...fs,
      write(fd, buffer, offset, length, position, cb) {
        if (room === 0) {
          process.nextTick(cb, Object.assign(new Error('no space left'), { code: 'ENOSPC' }));
          return;
        }
        const n = Math.min(length, room);
        room -= n;
        fs.write(fd, buffer, offset, n, position, cb);
      },
      writev: undefined,
    },
  });
  full.on('finish', () => console.log('finish'));
  full.end(text);
  const [err] = await once(full, 'error');
  console.log('full:', err.code, fs.readFileSync(file, 'latin1'), full.bytesWritten);
}

main();
