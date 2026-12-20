'use strict';

const fs = require('fs');
const path = require('path');
const zlib = require('zlib');

function error(fn) {
  try {
    fn();
    console.log('no error');
  } catch (e) {
    console.log(e.name, e.code, e.errno, e.message);
  }
}

// 1 MB of compressible, not-quite-repetitive data.
const big = Buffer.alloc(1024 * 1024);
for (let i = 0; i < big.length; i++) big[i] = (i * 7 + (i >> 10)) % 251;
const gz = zlib.gzipSync(big);
console.log(gz.length < big.length, zlib.gunzipSync(gz).equals(big));
console.log(zlib.inflateSync(zlib.deflateSync(big, { level: 1 })).equals(big));
console.log(zlib.inflateRawSync(zlib.deflateRawSync(big, { level: 9 })).equals(big));
console.log(zlib.inflateSync(zlib.deflateSync(big, { level: 0 })).equals(big));

const hello = zlib.gunzipSync(fs.readFileSync(path.join(__dirname, 'fixtures', 'hello.gz')));
console.log(Buffer.isBuffer(hello), JSON.stringify(hello.toString()));

// Inputs: strings, typed arrays and ArrayBuffers.
console.log(zlib.inflateSync(zlib.deflateSync('héllo')).toString());
console.log(zlib.gunzipSync(new Uint8Array(zlib.gzipSync(new Uint8Array([104, 105]))).buffer).toString());

// Headers, as zlib writes them.
console.log(zlib.gzipSync('x').subarray(0, 9).toString('hex'), zlib.gzipSync('x', { level: 9 })[8], zlib.gzipSync('x', { level: 1 })[8]);
for (const level of [0, 1, 4, 6, 9, -1, 5.5, -0.5]) console.log(level, zlib.deflateSync('x', { level }).subarray(0, 2).toString('hex'));

// Several gzip members, and padding after them.
console.log(zlib.gunzipSync(Buffer.concat([zlib.gzipSync('a'), zlib.gzipSync('b'), Buffer.alloc(3)])).toString());
console.log(zlib.inflateSync(Buffer.concat([zlib.deflateSync('a'), Buffer.from('xyz')])).toString());

error(() => zlib.inflateSync(Buffer.from('this is not zlib data')));
error(() => zlib.gunzipSync(Buffer.from('this is not gzip data')));
error(() => zlib.inflateRawSync(Buffer.from([0xff, 0xff, 0xff, 0xff])));
error(() => zlib.gunzipSync(Buffer.concat([zlib.gzipSync('a'), Buffer.from('xyz')])));
error(() => zlib.inflateSync(zlib.deflateSync('hello').subarray(0, 5)));
error(() => zlib.gunzipSync(zlib.gzipSync('hello').subarray(0, 15)));
error(() => zlib.inflateSync(Buffer.alloc(0)));
error(() => zlib.inflateRawSync(Buffer.alloc(0)));
error(() => {
  const b = zlib.deflateSync('hello');
  b[b.length - 1] ^= 1;
  zlib.inflateSync(b);
});
error(() => {
  const b = zlib.gzipSync('hello');
  b[b.length - 5] ^= 1;
  zlib.gunzipSync(b);
});
error(() => {
  const b = zlib.gzipSync('hello');
  b[b.length - 1] ^= 1;
  zlib.gunzipSync(b);
});
error(() => zlib.inflateSync(Buffer.from([0x78, 0xbb, 0, 0, 0, 0])));
error(() => zlib.inflateSync(Buffer.from([0x79, 0x9c, 0, 0])));
error(() => zlib.gunzipSync(Buffer.from([0x1f, 0x8b, 7, 0, 0, 0, 0, 0, 0, 0])));
error(() => zlib.gunzipSync(Buffer.from([0x1f, 0x8b, 8, 0xe0, 0, 0, 0, 0, 0, 0])));
error(() => zlib.gzipSync('a', { level: 10 }));
error(() => zlib.gzipSync('a', { level: '1' }));
error(() => zlib.gzipSync('a', { level: Infinity }));
error(() => zlib.gzipSync(5));
console.log(zlib.gunzipSync(zlib.gzipSync('nan', { level: NaN })).toString());

console.log(zlib.constants.Z_DATA_ERROR, zlib.constants.Z_BEST_COMPRESSION, zlib.constants.Z_MAX_CHUNK, Object.getPrototypeOf(zlib.constants));

zlib.gzip('callback', (err, out) => {
  console.log('gzip callback', err);
  zlib.gunzip(out, { level: 3 }, (err2, back) => {
    console.log('gunzip callback', err2, back.toString());
    zlib.inflate(Buffer.from('junk'), (err3) => console.log('inflate callback', err3.code, err3.message));
  });
});
error(() => zlib.gzip('x'));
console.log('sync code ends');
