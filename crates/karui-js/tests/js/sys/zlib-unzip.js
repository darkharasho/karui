'use strict';
// zlib.unzip/unzipSync take gzip or zlib (deflate) data. (Node's test-zlib-from-string.js.)
const zlib = require('zlib');

const text = 'unzip me '.repeat(20);
console.log(zlib.unzipSync(zlib.gzipSync(text)).toString() === text);
console.log(zlib.unzipSync(zlib.deflateSync(text)).toString() === text);
try {
  zlib.unzipSync(Buffer.from('not compressed'));
} catch (e) {
  console.log(e.code);
}
zlib.unzip(zlib.gzipSync('a'), (err, buf) => {
  console.log('gzip', err, buf.toString());
  zlib.unzip(zlib.deflateSync('b'), (err, buf) => console.log('deflate', err, buf.toString()));
});
