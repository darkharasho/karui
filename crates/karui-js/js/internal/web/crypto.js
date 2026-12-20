'use strict';

// The global `crypto`'s `getRandomValues` and `randomUUID` (Web Crypto), on the randomBytes op
// (src/ops/crypto.rs).

const { ops } = internal;
const { coded } = require('internal/errors');
const { DOMException } = require('internal/web/dom_exception');

const MAX_BYTES = 65536;

function isIntegerArray(view) {
  return (
    view instanceof Int8Array ||
    view instanceof Uint8Array ||
    view instanceof Uint8ClampedArray ||
    view instanceof Int16Array ||
    view instanceof Uint16Array ||
    view instanceof Int32Array ||
    view instanceof Uint32Array ||
    view instanceof BigInt64Array ||
    view instanceof BigUint64Array
  );
}

function getRandomValues(array) {
  if (arguments.length === 0) throw coded(TypeError, 'ERR_MISSING_ARGS', 'The "typedArray" argument must be specified');
  if (!isIntegerArray(array)) {
    throw new DOMException('The data argument must be an integer-type TypedArray', 'TypeMismatchError');
  }
  if (array.byteLength > MAX_BYTES) {
    throw new DOMException(
      `The ArrayBufferView's byte length (${array.byteLength}) exceeds the number of bytes of entropy available via this API (${MAX_BYTES})`,
      'QuotaExceededError',
    );
  }
  new Uint8Array(array.buffer, array.byteOffset, array.byteLength).set(ops.randomBytes(array.byteLength));
  return array;
}

const HEX = Array.from({ length: 256 }, (_, i) => i.toString(16).padStart(2, '0'));

// A version 4 (random) UUID.
function randomUUID() {
  const b = ops.randomBytes(16);
  b[6] = (b[6] & 0x0f) | 0x40;
  b[8] = (b[8] & 0x3f) | 0x80;
  const h = Array.from(b, (byte) => HEX[byte]);
  return `${h.slice(0, 4).join('')}-${h.slice(4, 6).join('')}-${h.slice(6, 8).join('')}-${h.slice(8, 10).join('')}-${h.slice(10).join('')}`;
}

class Crypto {
  getRandomValues(array) {
    if (arguments.length === 0) return getRandomValues();
    return getRandomValues(array);
  }

  randomUUID() {
    return randomUUID();
  }

  get [Symbol.toStringTag]() {
    return 'Crypto';
  }
}

const crypto = new Crypto();

module.exports = { crypto, Crypto, getRandomValues, randomUUID };
