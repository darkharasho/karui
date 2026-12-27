// Copyright Node.js contributors. All rights reserved.
//
// Permission is hereby granted, free of charge, to any person obtaining a copy
// of this software and associated documentation files (the "Software"), to
// deal in the Software without restriction, including without limitation the
// rights to use, copy, modify, merge, publish, distribute, sublicense, and/or
// sell copies of the Software, and to permit persons to whom the Software is
// furnished to do so, subject to the following conditions:
//
// The above copyright notice and this permission notice shall be included in
// all copies or substantial portions of the Software.
//
// THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
// IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
// FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
// AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
// LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING
// FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS
// IN THE SOFTWARE.

'use strict';

// node:crypto: hashes and HMACs (md5, sha1, sha256, sha512) and randomness, on the ops in
// src/ops/crypto.rs. Hash, Hmac, randomBytes and randomInt follow Node v24.22.3
// (lib/internal/crypto/hash.js and random.js); webcrypto is the global `crypto`
// (internal/web/crypto.js), as in Node.
//
// Hash and Hmac hold their state in a resource that is freed when the digest is made. Not here yet: ciphers, keys, signing, KDFs, subtle and the rest.

const { ops } = internal;
const { Buffer } = require('buffer');
const { coded, codes } = require('internal/errors');
const { validateFunction, validateNumber, validateObject, validateString } = require('internal/validators');
const web = require('internal/web/crypto');
const LazyTransform = require('internal/lazy_transform');

const {
  ERR_CRYPTO_HASH_FINALIZED,
  ERR_CRYPTO_HASH_UPDATE_FAILED,
  ERR_CRYPTO_INVALID_DIGEST,
  ERR_CRYPTO_TIMING_SAFE_EQUAL_LENGTH,
  ERR_INVALID_ARG_TYPE,
  ERR_OUT_OF_RANGE,
} = codes;

// --- Hashes ------------------------------------------------------------------------------------

// OpenSSL's names for the digests here, lower-cased.
const DIGESTS = new Map();
for (const [digest, names] of [
  ['md5', ['md5', 'rsa-md5', 'ssl3-md5', 'md5withrsaencryption', '1.2.840.113549.2.5']],
  ['sha1', ['sha1', 'sha-1', 'ssl3-sha1', 'rsa-sha1', 'rsa-sha1-2', 'sha1withrsaencryption', '1.3.14.3.2.26']],
  ['sha256', ['sha256', 'sha-256', 'sha2-256', 'rsa-sha256', 'sha256withrsaencryption', '2.16.840.1.101.3.4.2.1']],
  ['sha512', ['sha512', 'sha-512', 'sha2-512', 'rsa-sha512', 'sha512withrsaencryption', '2.16.840.1.101.3.4.2.3']],
]) {
  for (const name of names) DIGESTS.set(name, digest);
}

// Other digests OpenSSL knows. Asking for one is OpenSSL's "unsupported" error rather than
// "Digest method not supported", which is for names OpenSSL does not know.
const OTHER_DIGESTS = new Set([
  'md4', 'rsa-md4', 'md4withrsaencryption', 'mdc2', 'rsa-mdc2', 'whirlpool', 'md5-sha1', 'sm3',
  'sha224', 'sha-224', 'sha2-224', 'rsa-sha224', 'sha224withrsaencryption',
  'sha384', 'sha-384', 'sha2-384', 'rsa-sha384', 'sha384withrsaencryption',
  'sha512-224', 'sha-512/224', 'sha2-512/224', 'rsa-sha512/224',
  'sha512-256', 'sha-512/256', 'sha2-512/256', 'rsa-sha512/256',
  'sha3-224', 'sha3-256', 'sha3-384', 'sha3-512', 'shake128', 'shake256',
  'ripemd', 'ripemd160', 'ripemd-160', 'rmd160', 'rsa-ripemd160', 'blake2b512', 'blake2s256',
]);

function unsupported() {
  const err = new Error('error:0308010C:digital envelope routines::unsupported');
  err.library = 'digital envelope routines';
  err.reason = 'unsupported';
  err.code = 'ERR_OSSL_EVP_UNSUPPORTED';
  return err;
}

// The digest `algorithm` names, or throws `unknown()`.
function digestName(algorithm, unknown) {
  const lower = algorithm.toLowerCase();
  const digest = DIGESTS.get(lower);
  if (digest !== undefined) return digest;
  throw OTHER_DIGESTS.has(lower) ? unsupported() : unknown();
}

function createResource(digest, key) {
  try {
    return ops.hashCreate(digest, key);
  } catch {
    throw unsupported();
  }
}

const kId = Symbol('kId');
const kFinalized = Symbol('kFinalized');
// A hash's digest once it is made, by digest() or by the end of its stream. Either still gives it
// after the other.
const kDigest = Symbol('kDigest');

function bytesOf(view) {
  return new Uint8Array(view.buffer, view.byteOffset, view.byteLength);
}

function Hash(algorithm, options) {
  if (!new.target) return new Hash(algorithm, options);
  if (algorithm instanceof Hash) {
    this[kId] = ops.hashCopy(algorithm[kId]);
  } else {
    validateString(algorithm, 'algorithm');
    const digest = digestName(algorithm, () => new Error('Digest method not supported'));
    this[kId] = createResource(digest);
  }
  this[kFinalized] = false;
  Reflect.apply(LazyTransform, this, [options]);
}
Object.setPrototypeOf(Hash.prototype, LazyTransform.prototype);
Object.setPrototypeOf(Hash, LazyTransform);

Hash.prototype.copy = function copy(options) {
  if (this[kFinalized]) throw new ERR_CRYPTO_HASH_FINALIZED();
  return new Hash(this, options);
};

Hash.prototype.update = function update(data, encoding) {
  if (this[kFinalized]) throw new ERR_CRYPTO_HASH_FINALIZED();
  let bytes;
  if (typeof data === 'string') {
    bytes = Buffer.from(data, encoding && Buffer.isEncoding(encoding) ? encoding : 'utf8');
  } else if (ArrayBuffer.isView(data)) {
    bytes = bytesOf(data);
  } else {
    throw new ERR_INVALID_ARG_TYPE('data', ['string', 'Buffer', 'TypedArray', 'DataView'], data);
  }
  if (this[kDigest] !== undefined) throw new ERR_CRYPTO_HASH_UPDATE_FAILED();
  ops.hashUpdate(this[kId], bytes);
  return this;
};

Hash.prototype._transform = function _transform(chunk, encoding, callback) {
  if (this[kFinalized]) {
    callback(new ERR_CRYPTO_HASH_UPDATE_FAILED());
    return;
  }
  this.update(chunk, encoding);
  callback();
};

Hash.prototype._flush = function _flush(callback) {
  this[kDigest] ??= ops.hashDigest(this[kId]);
  this.push(Buffer.from(this[kDigest]));
  callback();
};

// The digest as a Buffer, or a string in `encoding` when it is one.
function encodeDigest(bytes, encoding) {
  const buf = Buffer.from(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  if (encoding && `${encoding}` !== 'buffer' && Buffer.isEncoding(`${encoding}`)) return buf.toString(`${encoding}`);
  return buf;
}

Hash.prototype.digest = function digest(outputEncoding) {
  if (this[kFinalized]) throw new ERR_CRYPTO_HASH_FINALIZED();
  this[kDigest] ??= ops.hashDigest(this[kId]);
  this[kFinalized] = true;
  return encodeDigest(Uint8Array.from(this[kDigest]), outputEncoding);
};

// An HMAC key: a string (in `encoding`, default UTF-8), an ArrayBuffer or a view of one.
function prepareKey(key, encoding) {
  if (typeof key === 'string') return Buffer.from(key, encoding && Buffer.isEncoding(encoding) ? encoding : 'utf8');
  if (ArrayBuffer.isView(key)) return bytesOf(key);
  if (key instanceof ArrayBuffer || (typeof SharedArrayBuffer === 'function' && key instanceof SharedArrayBuffer)) {
    return new Uint8Array(key);
  }
  throw new ERR_INVALID_ARG_TYPE(
    'key',
    ['string', 'ArrayBuffer', 'Buffer', 'TypedArray', 'DataView', 'KeyObject', 'CryptoKey'],
    key,
  );
}

function Hmac(hmac, key, options) {
  if (!new.target) return new Hmac(hmac, key, options);
  validateString(hmac, 'hmac');
  const keyBytes = prepareKey(key, options?.encoding);
  const digest = digestName(hmac, () => new ERR_CRYPTO_INVALID_DIGEST(hmac));
  this[kId] = createResource(digest, keyBytes);
  this[kFinalized] = false;
  Reflect.apply(LazyTransform, this, [options]);
}
Object.setPrototypeOf(Hmac.prototype, LazyTransform.prototype);
Object.setPrototypeOf(Hmac, LazyTransform);

Hmac.prototype.update = Hash.prototype.update;
Hmac.prototype._transform = Hash.prototype._transform;

Hmac.prototype._flush = function _flush(callback) {
  this.push(this.digest());
  callback();
};

Hmac.prototype.digest = function digest(outputEncoding) {
  // A second digest is empty.
  if (this[kFinalized]) return encodeDigest(new Uint8Array(0), outputEncoding);
  const bytes = ops.hashDigest(this[kId]);
  this[kFinalized] = true;
  return encodeDigest(bytes, outputEncoding);
};

function createHash(algorithm, options) {
  return new Hash(algorithm, options);
}

function createHmac(hmac, key, options) {
  return new Hmac(hmac, key, options);
}

// --- Randomness --------------------------------------------------------------------------------

const kMaxPossibleLength = 2 ** 31 - 1;

function assertSize(size) {
  validateNumber(size, 'size');
  if (Number.isNaN(size) || size > kMaxPossibleLength || size < 0) {
    throw new ERR_OUT_OF_RANGE('size', `>= 0 && <= ${kMaxPossibleLength}`, size);
  }
  return size >>> 0;
}

function randomBuffer(size) {
  const bytes = ops.randomBytes(size);
  return Buffer.from(bytes.buffer, bytes.byteOffset, bytes.byteLength);
}

// The callback form runs the callback after the current phase of the event loop, as Node's
// thread-pool job does.
function randomBytes(size, callback) {
  size = assertSize(size);
  if (callback !== undefined) validateFunction(callback, 'callback');
  const buf = randomBuffer(size);
  if (callback === undefined) return buf;
  setImmediate(() => callback(null, buf));
}

// The largest integer 6 bytes hold.
const RAND_MAX = 0xFFFF_FFFF_FFFF;

// Random bytes for randomInt, 6 per draw.
let randomCache = Buffer.alloc(0);
let randomCacheOffset = 0;

// An integer in [min, max).
function randomInt(min, max, callback) {
  const minNotSpecified = typeof max === 'undefined' || typeof max === 'function';
  if (minNotSpecified) {
    callback = max;
    max = min;
    min = 0;
  }
  const isSync = typeof callback === 'undefined';
  if (!isSync) validateFunction(callback, 'callback');
  if (!Number.isSafeInteger(min)) throw new ERR_INVALID_ARG_TYPE('min', 'a safe integer', min);
  if (!Number.isSafeInteger(max)) throw new ERR_INVALID_ARG_TYPE('max', 'a safe integer', max);
  if (max <= min) throw new ERR_OUT_OF_RANGE('max', `greater than the value of "min" (${min})`, max);
  const range = max - min;
  if (!(range <= RAND_MAX)) throw new ERR_OUT_OF_RANGE(`max${minNotSpecified ? '' : ' - min'}`, `<= ${RAND_MAX}`, range);
  // x % range is unbiased for x drawn uniformly from [0, randLimit).
  const randLimit = RAND_MAX - (RAND_MAX % range);
  for (;;) {
    if (randomCacheOffset === randomCache.length) {
      randomCache = randomBuffer(6 * 1024);
      randomCacheOffset = 0;
    }
    const x = randomCache.readUIntBE(randomCacheOffset, 6);
    randomCacheOffset += 6;
    if (x < randLimit) {
      const n = (x % range) + min;
      if (isSync) return n;
      process.nextTick(callback, undefined, n);
      return;
    }
  }
}

function randomUUID(options) {
  if (options !== undefined) validateObject(options, 'options');
  return web.randomUUID();
}

function getRandomValues(array) {
  return web.crypto.getRandomValues(array);
}

function isAnyArrayBuffer(value) {
  return value instanceof ArrayBuffer || (typeof SharedArrayBuffer === 'function' && value instanceof SharedArrayBuffer);
}

function timingSafeBytes(value, name) {
  if (ArrayBuffer.isView(value)) return bytesOf(value);
  if (isAnyArrayBuffer(value)) return new Uint8Array(value);
  throw coded(TypeError, 'ERR_INVALID_ARG_TYPE', `The "${name}" argument must be an instance of ArrayBuffer, Buffer, TypedArray, or DataView.`);
}

function timingSafeEqual(buf1, buf2) {
  const a = timingSafeBytes(buf1, 'buf1');
  const b = timingSafeBytes(buf2, 'buf2');
  if (a.byteLength !== b.byteLength) throw new ERR_CRYPTO_TIMING_SAFE_EQUAL_LENGTH();
  // Every byte is compared, whatever the earlier ones were.
  let diff = 0;
  for (let i = 0; i < a.length; i++) diff |= a[i] ^ b[i];
  return diff === 0;
}

module.exports = {
  createHash,
  createHmac,
  getRandomValues,
  randomBytes,
  randomInt,
  randomUUID,
  timingSafeEqual,
  Hash,
  Hmac,
  webcrypto: web.crypto,
};
