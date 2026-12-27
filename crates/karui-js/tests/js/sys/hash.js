'use strict';

const crypto = require('crypto');

console.log(crypto.createHash('md5').update('').digest('hex'));
console.log(crypto.createHash('sha256').update('abc').digest('hex'));
console.log(crypto.createHash('sha1').update(Buffer.from('hello ')).update(Buffer.from('world')).digest('hex'));
console.log(crypto.createHash('sha512').update('abc').digest('base64'));
// RFC 4231 test case 2.
console.log(crypto.createHmac('sha256', 'Jefe').update('what do ya want for nothing?').digest('base64url'));
console.log(crypto.createHmac('md5', Buffer.from('key')).update('The quick brown fox jumps over the lazy dog').digest('hex'));
console.log(crypto.createHmac('sha1', new Uint8Array([1, 2, 3])).update('x').digest('hex'));
console.log(crypto.createHmac('sha512', 'k').update('x').digest('hex').length);

// Encodings in and out.
const digest = crypto.createHash('sha256').update('616263', 'hex').digest();
console.log(Buffer.isBuffer(digest), digest.length, digest.toString('hex').slice(0, 8));
console.log(crypto.createHash('md5').update('héllo', 'latin1').digest('hex'));
console.log(crypto.createHash('md5').update(new DataView(new Uint8Array([97]).buffer)).digest('hex'));

// Aliases, as OpenSSL names them.
for (const name of ['SHA256', 'sha-256', 'RSA-SHA1', 'sha2-512', 'MD5']) {
  console.log(name, crypto.createHash(name).update('a').digest('hex').slice(0, 8));
}

// copy() carries the state so far; the copies then diverge.
const h = crypto.createHash('sha256').update('ab');
const copy = h.copy();
console.log(h.update('c').digest('hex') === copy.update('c').digest('hex'));

function error(fn) {
  try {
    fn();
    console.log('no error');
  } catch (e) {
    console.log(e.name, e.code, e.message);
  }
}

const done = crypto.createHash('md5');
done.digest();
error(() => done.digest());
error(() => done.update('x'));
error(() => done.copy());
const mac = crypto.createHmac('md5', 'k');
mac.digest();
console.log(JSON.stringify(mac.digest('hex')), mac.digest().length);
error(() => mac.update('x'));

error(() => crypto.createHash('nope'));
error(() => crypto.createHmac('nope', 'k'));
error(() => crypto.createHash('md4'));
error(() => crypto.createHmac('whirlpool', 'k'));
error(() => crypto.createHash());
error(() => crypto.createHash('md5').update(5));
error(() => crypto.createHmac('md5'));
console.log(crypto.createHash('md5') instanceof crypto.Hash, crypto.createHmac('md5', 'k') instanceof crypto.Hmac);

// Used as streams.
const { once } = require('events');
(async () => {
  const streamed = crypto.createHash('sha1');
  streamed.end('abc');
  const [chunk] = await once(streamed, 'data');
  console.log('streamed:', chunk.toString('hex'));
  try {
    streamed.update('d');
  } catch (err) {
    console.log(err.code);
  }
  console.log('then digest():', streamed.digest('hex'));
  const done = crypto.createHash('sha1');
  done.digest();
  done.write('x');
  console.log('written after digest():', (await once(done, 'error'))[0].code);
  const hmac = crypto.createHmac('sha1', 'k');
  hmac.setEncoding('hex');
  hmac.end('abc');
  console.log('hmac:', (await once(hmac, 'data'))[0], JSON.stringify(hmac.digest('hex')));
  // Ended once digest() was called, it still ends, and a hash gives its digest again.
  for (const [name, hash] of [['Hash', crypto.createHash('sha1')], ['Hmac', crypto.createHmac('sha1', 'k')]]) {
    const digest = hash.update('abc').digest('hex');
    hash.on('error', (err) => console.log(name, 'error', err.message));
    hash.on('data', (chunk) => console.log(name, 'data', chunk.toString('hex') === digest));
    hash.on('end', () => console.log(name, 'end'));
    hash.end();
    await once(hash, 'close');
  }
})();
