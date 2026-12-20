'use strict';
// zlib.constants and zlib.codes are frozen; output past maxOutputLength (default
// buffer.kMaxLength, read when zlib loads) is a RangeError ERR_BUFFER_TOO_LARGE.
// (Node's test-zlib-const.js and test-zlib-kmaxlength-rangeerror.js.)
const buffer = require('buffer');
const old = buffer.kMaxLength;
buffer.kMaxLength = 64;
const zlib = require('zlib');
buffer.kMaxLength = old;

try { zlib.constants.Z_OK = 1; } catch (e) { console.log('constants', e.name); }
console.log(Object.isFrozen(zlib.constants), zlib.codes.Z_OK, zlib.codes['-3']);
try { zlib.codes.Z_OK = 1; } catch (e) { console.log('codes.Z_OK', e.name); }
try { zlib.codes = {}; } catch (e) { console.log('codes', e.name); }
console.log(Object.isFrozen(zlib.codes));

// 128 bytes of 'a' (gzip): more than the patched kMaxLength.
const encoded = Buffer.from('H4sIAAAAAAAAA0tMHFgAAIw2K/GAAAAA', 'base64');
try { zlib.gunzipSync(encoded); } catch (e) { console.log('sync', e.name, e.code, e.message); }
const small = zlib.gzipSync('hello world');
try {
  zlib.gunzipSync(small, { maxOutputLength: 5 });
} catch (e) {
  console.log('option', e.name, e.code, e.message);
}
console.log(zlib.gunzipSync(small, { maxOutputLength: 11 }).toString());
try { zlib.gunzipSync(small, { maxOutputLength: 0 }); } catch (e) { console.log('range', e.code); }
zlib.gunzip(encoded, (err) => console.log('async', err.name, err.code));
