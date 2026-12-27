'use strict';

// createReadStream and createWriteStream: ranges, chunk sizes, borrowed descriptors, errors, and
// the ways libraries lean on them (a hash at the end of a pipe, graceful-fs replacing the classes).

const fs = require('fs');
const path = require('path');
const crypto = require('crypto');
const { once } = require('events');
const { Readable } = require('stream');
const { pipeline, finished } = require('stream/promises');
const { makeTmp, scrub } = require('./_tmp');

const dir = makeTmp('streams');
const file = (name) => path.join(dir, name);
const sha512 = (data) => crypto.createHash('sha512').update(data).digest('base64');

const big = Buffer.alloc(300_000);
for (let i = 0; i < big.length; i++) big[i] = (i * 31) >> 3;

async function read(stream) {
  const chunks = [];
  for await (const chunk of stream) chunks.push(chunk);
  return chunks;
}

async function failure(stream) {
  const events = [];
  stream.on('open', () => events.push('open'));
  stream.on('close', () => events.push('close'));
  const [err] = await once(stream, 'error');
  await new Promise(setImmediate);
  return `${err.code} ${err.syscall} ${scrub(err.message, dir)} [${events}]`;
}

async function main() {
  // Writing.
  const out = fs.createWriteStream(file('big'));
  const events = [];
  for (const name of ['open', 'ready', 'finish', 'close']) out.on(name, () => events.push(name));
  console.log('new:', out.pending, out.path === file('big'), out.flags, out.mode, out.autoClose, out instanceof fs.WriteStream);
  await pipeline(Readable.from([big.subarray(0, 1000), big.subarray(1000)]), out);
  await new Promise(setImmediate);
  console.log('written:', out.bytesWritten, fs.readFileSync(file('big')).equals(big), out.fd, events.join());

  const text = fs.createWriteStream(file('text'), { encoding: 'latin1' });
  text.write('h\u00e9');
  text.write('llo', 'utf8');
  await new Promise((done) => text.close(done));
  console.log('close(cb):', fs.readFileSync(file('text')), text.closed);
  await new Promise((done) => text.close(done));

  const append = fs.createWriteStream(file('text'), { flags: 'a', flush: true });
  append.end('!');
  await finished(append);
  const at = fs.createWriteStream(file('text'), { flags: 'r+', start: 1 });
  at.write('--');
  at.end('+');
  await finished(at);
  console.log('append, start:', fs.readFileSync(file('text'), 'latin1'));

  // On a descriptor of the caller's.
  const wfd = fs.openSync(file('fd'), 'w');
  const onFd = fs.createWriteStream('', { fd: wfd, autoClose: false });
  console.log('fd:', onFd.fd === wfd, onFd.pending, onFd.path);
  onFd.end('0123456789');
  await once(onFd, 'finish');
  fs.writeSync(wfd, 'ab');
  fs.closeSync(wfd);

  const rfd = fs.openSync(file('fd'), 'r');
  for (const [start, end] of [[2, 5], [8, 100], [0, 0]]) {
    const part = fs.createReadStream('', { fd: rfd, autoClose: false, start, end });
    console.log('range:', start, end, Buffer.concat(await read(part)).toString(), part.bytesRead);
  }
  fs.closeSync(rfd);

  // Reading.
  const sizes = async (options) => (await read(fs.createReadStream(file('big'), options))).map((c) => c.length).join();
  console.log('chunks:', await sizes());
  console.log('chunks of 128 KiB:', await sizes({ highWaterMark: 128 * 1024 }));
  console.log('text:', await read(fs.createReadStream(file('fd'), 'utf8')), await read(fs.createReadStream(file('fd'), { encoding: 'hex', end: 1 })));
  fs.writeFileSync(file('empty'), '');
  console.log('empty:', await read(fs.createReadStream(file('empty'))));

  // A hash at the end of a pipe, as electron-updater checks a download.
  const hash = crypto.createHash('sha512');
  hash.setEncoding('base64');
  const source = fs.createReadStream(file('big'), { highWaterMark: 1024 * 1024 });
  const digest = await new Promise((resolve, reject) => {
    hash.on('error', reject);
    source.on('error', reject)
      .on('end', () => {
        hash.end();
        resolve(hash.read());
      })
      .pipe(hash, { end: false });
  });
  console.log('piped hash:', digest === sha512(big));
  const hashed = crypto.createHash('sha1');
  hashed.end('abc');
  console.log('as a stream:', Buffer.concat(await read(hashed)).toString('hex'), hashed.digest('hex'));
  const hmac = crypto.createHmac('sha256', 'key');
  hmac.setEncoding('hex');
  hmac.end('abc');
  console.log('hmac:', (await read(hmac)).join('') === crypto.createHmac('sha256', 'key').update('abc').digest('hex'));

  // Errors.
  console.log(await failure(fs.createReadStream(file('missing'))));
  console.log(await failure(fs.createWriteStream(file('no/dir'))));
  console.log(await failure(fs.createReadStream(dir).resume()));
  const readOnly = fs.openSync(file('fd'), 'r');
  const bad = fs.createWriteStream('', { fd: readOnly });
  bad.write('x');
  console.log(await failure(bad), bad.fd);
  for (const make of [
    () => fs.createReadStream(5),
    () => fs.createReadStream('a\0b'),
    () => fs.createReadStream('', { fd: 'x' }),
    () => fs.createReadStream('x', { start: 5, end: 2 }),
    () => fs.createReadStream('x', { start: -1 }),
    () => fs.createReadStream('x', 5),
    () => fs.createWriteStream('x', { start: 'a' }),
    () => fs.createWriteStream('x', { flush: 1 }),
  ]) {
    try {
      make();
      console.log('no error');
    } catch (err) {
      console.log(err.name, err.code, err.message);
    }
  }

  // Destroyed while a read is under way: the descriptor is closed once.
  const cut = fs.createReadStream(file('big'), { highWaterMark: 10 });
  cut.once('data', () => cut.destroy());
  await once(cut, 'close');
  console.log('destroyed:', cut.bytesRead < big.length, cut.fd, cut.destroyed);

  // graceful-fs replaces the classes with its own, whose open() it supplies.
  const NodeReadStream = fs.ReadStream;
  function Patched(...args) {
    NodeReadStream.apply(this, args);
  }
  Patched.prototype = Object.create(NodeReadStream.prototype);
  Patched.prototype.open = function () {
    fs.open(this.path, this.flags, this.mode, (err, fd) => {
      if (err) {
        this.destroy();
        this.emit('error', err);
      } else {
        this.fd = fd;
        this.emit('open', fd);
        this.read();
      }
    });
  };
  console.log('patched:', Buffer.concat(await read(new Patched(file('fd')))).toString());
  console.log('classes:', fs.FileReadStream === fs.ReadStream, fs.FileWriteStream === fs.WriteStream, fs.ReadStream(file('fd')).destroy() instanceof Readable);
  fs.ReadStream = Patched;
  console.log('replaced:', fs.ReadStream === Patched);
}

main();
