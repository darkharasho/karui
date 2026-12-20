'use strict';

const crypto = require('crypto');

function error(fn) {
  try {
    fn();
    console.log('no error');
  } catch (e) {
    console.log(e.name, e.code, e.message);
  }
}

const bytes = crypto.randomBytes(16);
console.log(bytes.length, Buffer.isBuffer(bytes));
console.log(crypto.randomBytes(0).length);
error(() => crypto.randomBytes(-1));
error(() => crypto.randomBytes('8'));
error(() => crypto.randomBytes(2 ** 31));

const uuid = /^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/;
console.log(uuid.test(crypto.randomUUID()), crypto.randomUUID() !== crypto.randomUUID());

console.log(crypto.timingSafeEqual(Buffer.from('abc'), Buffer.from('abc')));
console.log(crypto.timingSafeEqual(Buffer.from('abc'), new Uint8Array([97, 98, 100])));
console.log(crypto.timingSafeEqual(new Uint16Array([1]), new Uint8Array([1, 0]).buffer));
error(() => crypto.timingSafeEqual(Buffer.alloc(1), Buffer.alloc(2)));
error(() => crypto.timingSafeEqual('a', Buffer.alloc(1)));

let inRange = true;
const seen = new Set();
for (let i = 0; i < 200; i++) {
  const n = crypto.randomInt(5);
  if (!Number.isInteger(n) || n < 0 || n >= 5) inRange = false;
  seen.add(n);
  const m = crypto.randomInt(-3, 3);
  if (!Number.isInteger(m) || m < -3 || m >= 3) inRange = false;
}
console.log(inRange, seen.size > 1);
error(() => crypto.randomInt(5.5));
error(() => crypto.randomInt(5, 2));
error(() => crypto.randomInt(2 ** 49));
error(() => crypto.randomInt(0, 2 ** 49));

const web = crypto.webcrypto;
console.log(web === globalThis.crypto, web.getRandomValues(new Uint32Array(4)).length);
console.log(crypto.getRandomValues(new Uint8Array(3)).length);

crypto.randomBytes(8, (err, buf) => console.log('randomBytes callback', err, buf.length, Buffer.isBuffer(buf)));
crypto.randomInt(10, (err, n) => console.log('randomInt callback', err, n >= 0 && n < 10));
console.log('sync code ends');
