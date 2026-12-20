'use strict';

// node:buffer: the `buffer` package (js/vendor/buffer.js), whose Buffer is a Uint8Array with
// Buffer.prototype in between, as in Node. Converting between strings and bytes (Buffer.from of a
// string, toString, write) goes through the text ops (src/ops/text.rs) instead of the package's
// JavaScript, for speed and for Node's exact rules; byteLength follows Node's.

const { ops } = internal;
const vendored = require('vendor/buffer');
const { coded, outOfRange, invalidArgType } = require('internal/errors');
const { normalizeEncoding, encodeString } = require('internal/web/text');
const { atob, btoa } = require('internal/web/base64');
const { Blob, File } = require('internal/web/blob');

const { Buffer } = vendored;
// The bundler renamed the function (`Buffer2`).
Object.defineProperty(Buffer, 'name', { value: 'Buffer' });

function unknownEncoding(encoding) {
  return coded(TypeError, 'ERR_UNKNOWN_ENCODING', `Unknown encoding: ${encoding}`);
}

function encodingOf(encoding) {
  const normalized = normalizeEncoding(encoding);
  if (normalized === undefined) throw unknownEncoding(encoding);
  return normalized;
}

// `bytes` (a Uint8Array) as a Buffer over the same memory.
function asBuffer(bytes) {
  return Buffer.from(bytes.buffer, bytes.byteOffset, bytes.byteLength);
}

// UTF-16LE keeps lone surrogates, which a Rust string cannot, so it is decoded here.
function utf16leSlice(bytes) {
  let out = '';
  const end = bytes.length - (bytes.length % 2);
  for (let i = 0; i < end; i += 0x2000) {
    const units = [];
    for (let j = i; j < Math.min(end, i + 0x2000); j += 2) units.push(bytes[j] | (bytes[j + 1] << 8));
    out += String.fromCharCode(...units);
  }
  return out;
}

function decodeBytes(bytes, encoding) {
  return encoding === 'utf16le' ? utf16leSlice(bytes) : ops.textDecode(bytes, encoding);
}

const originalFrom = Buffer.from;
// Node's rule for Buffer.from: an encoding that is not a non-empty string means UTF-8.
Buffer.from = function from(value, encodingOrOffset, length) {
  if (typeof value === 'string') {
    const encoding = typeof encodingOrOffset === 'string' && encodingOrOffset !== '' ? encodingOf(encodingOrOffset) : 'utf8';
    return asBuffer(encodeString(value, encoding));
  }
  return Reflect.apply(originalFrom, this, [value, encodingOrOffset, length]);
};

// Node's toString: `start` and `end` clamped to the buffer.
Buffer.prototype.toString = function toString(encoding, start, end) {
  const length = this.length;
  if (arguments.length === 0) return ops.textDecode(this, 'utf8');
  if (start <= 0) start = 0;
  else if (start >= length) return '';
  else start = Math.trunc(start) || 0;
  if (end === undefined || end > length) end = length;
  else end = Math.trunc(end) || 0;
  if (end <= start) return '';
  const view = start === 0 && end === length ? this : this.subarray(start, end);
  // Only `undefined` means UTF-8 here; `null` and '' are unknown encodings, as in Node.
  if (encoding === null || encoding === '') throw unknownEncoding(encoding);
  return decodeBytes(view, encoding === undefined ? 'utf8' : encodingOf(encoding));
};
Buffer.prototype.toLocaleString = Buffer.prototype.toString;

// fill(value, offset?, end?, encoding?): the package's fill, after Node's check of a string
// value's encoding (which may stand in for offset or end).
const originalFill = Buffer.prototype.fill;
Buffer.prototype.fill = function fill(value, offset, end, encoding) {
  if (typeof value === 'string') {
    if (typeof offset === 'string') encoding = offset;
    else if (typeof end === 'string') encoding = end;
    if (typeof encoding === 'string' && normalizeEncoding(encoding) === undefined) throw unknownEncoding(encoding);
  }
  return Reflect.apply(originalFill, this, arguments);
};

function validateOffset(value, name, max) {
  if (typeof value !== 'number') throw invalidArgType(name, 'number', value);
  if (!Number.isInteger(value) || value < 0 || value > max) throw outOfRange(name, `>= 0 && <= ${max}`, value);
}

// Node's write: `(string, offset?, length?, encoding?)`, with the encoding allowed in place of
// offset or length. Writes whole characters only, and returns how many bytes it wrote.
Buffer.prototype.write = function write(string, offset, length, encoding) {
  if (typeof string !== 'string') throw invalidArgType('argument', 'string', string);
  if (offset === undefined) {
    offset = 0;
    length = this.length;
  } else if (length === undefined && typeof offset === 'string') {
    encoding = offset;
    length = this.length;
    offset = 0;
  } else {
    validateOffset(offset, 'offset', this.length);
    const remaining = this.length - offset;
    if (length === undefined) {
      length = remaining;
    } else if (typeof length === 'string') {
      encoding = length;
      length = remaining;
    } else {
      validateOffset(length, 'length', this.length);
      if (length > remaining) length = remaining;
    }
  }
  const normalized = encodingOf(encoding);
  const bytes = encodeString(string, normalized);
  let n = Math.min(bytes.length, length);
  if (n < bytes.length) {
    if (normalized === 'utf8') {
      while (n > 0 && (bytes[n] & 0xc0) === 0x80) n--;
    } else if (normalized === 'utf16le') {
      n -= n % 2;
    }
  }
  this.set(bytes.subarray(0, n), offset);
  return n;
};

function utf8ByteLength(string) {
  let bytes = 0;
  for (let i = 0; i < string.length; i++) {
    const code = string.charCodeAt(i);
    if (code < 0x80) bytes += 1;
    else if (code < 0x800) bytes += 2;
    else if (code >= 0xd800 && code <= 0xdbff && i + 1 < string.length) {
      const next = string.charCodeAt(i + 1);
      if (next >= 0xdc00 && next <= 0xdfff) {
        bytes += 4;
        i++;
      } else {
        bytes += 3;
      }
    } else bytes += 3;
  }
  return bytes;
}

// Node's estimate for base64: from the length, less the padding.
function base64ByteLength(string) {
  let bytes = string.length;
  if (bytes > 0 && string.charCodeAt(bytes - 1) === 0x3d) bytes--;
  if (bytes > 1 && string.charCodeAt(bytes - 1) === 0x3d) bytes--;
  return (bytes * 3) >>> 2;
}

const originalByteLength = Buffer.byteLength;
Buffer.byteLength = function byteLength(string, encoding) {
  if (typeof string !== 'string') {
    // As Node: any view or ArrayBuffer, shared ones too, is its byteLength.
    if (ArrayBuffer.isView(string) || string instanceof ArrayBuffer ||
        (typeof SharedArrayBuffer === 'function' && string instanceof SharedArrayBuffer)) {
      return string.byteLength;
    }
    return Reflect.apply(originalByteLength, this, [string, encoding]);
  }
  switch (normalizeEncoding(encoding) ?? 'utf8') {
    case 'utf8':
      return utf8ByteLength(string);
    case 'utf16le':
      return string.length * 2;
    case 'latin1':
    case 'ascii':
      return string.length;
    case 'hex':
      return string.length >>> 1;
    default:
      return base64ByteLength(string);
  }
};

Buffer.isEncoding = function isEncoding(encoding) {
  return typeof encoding === 'string' && encoding.length !== 0 && normalizeEncoding(encoding) !== undefined;
};

// --- Node's argument checks ---------------------------------------------------------------------
//
// The number read*/write* methods are Node's (internal/buffer_rw.js). alloc, compare, equals and
// copy check their arguments as Node v24.22.3 lib/buffer.js does (MIT, see js/LICENSES-node.md).
// Buffer() called as a function keeps the package's checks.

require('internal/buffer_rw').addBufferPrototypeMethods(Buffer.prototype);

const { validateInteger, validateNumber } = require('internal/validators');
const { ERR_BUFFER_OUT_OF_BOUNDS, ERR_INVALID_ARG_TYPE, ERR_OUT_OF_RANGE } = require('internal/errors').codes;
const { kMaxLength } = vendored;

for (const name of ['alloc', 'allocUnsafe', 'allocUnsafeSlow']) {
  const original = Buffer[name];
  Buffer[name] = {
    [name](size, ...rest) {
      validateNumber(size, 'size', 0, kMaxLength);
      return Reflect.apply(original, this, [size, ...rest]);
    },
  }[name];
}

function isUint8Array(value) {
  return value instanceof Uint8Array;
}

// -1, 0 or 1, as memcmp orders `a[aStart, aEnd)` and `b[bStart, bEnd)`.
function compareBytes(a, b, aStart = 0, aEnd = a.length, bStart = 0, bEnd = b.length) {
  const n = Math.min(aEnd - aStart, bEnd - bStart);
  for (let i = 0; i < n; i++) {
    const x = a[aStart + i];
    const y = b[bStart + i];
    if (x !== y) return x < y ? -1 : 1;
  }
  const aLength = aEnd - aStart;
  const bLength = bEnd - bStart;
  return aLength < bLength ? -1 : aLength > bLength ? 1 : 0;
}

Buffer.compare = function compare(buf1, buf2) {
  if (!isUint8Array(buf1)) throw new ERR_INVALID_ARG_TYPE('buf1', ['Buffer', 'Uint8Array'], buf1);
  if (!isUint8Array(buf2)) throw new ERR_INVALID_ARG_TYPE('buf2', ['Buffer', 'Uint8Array'], buf2);
  if (buf1 === buf2) return 0;
  return compareBytes(buf1, buf2);
};

Buffer.prototype.equals = function equals(otherBuffer) {
  if (!isUint8Array(otherBuffer)) throw new ERR_INVALID_ARG_TYPE('otherBuffer', ['Buffer', 'Uint8Array'], otherBuffer);
  if (this === otherBuffer) return true;
  if (this.byteLength !== otherBuffer.byteLength) return false;
  return this.byteLength === 0 || compareBytes(this, otherBuffer) === 0;
};

function checkOffset(value, name, max = Number.MAX_SAFE_INTEGER) {
  validateInteger(value, name, 0, max);
}

Buffer.prototype.compare = function compare(target, targetStart, targetEnd, sourceStart, sourceEnd) {
  if (!isUint8Array(target)) throw new ERR_INVALID_ARG_TYPE('target', ['Buffer', 'Uint8Array'], target);
  if (arguments.length === 1) return compareBytes(this, target);
  if (targetStart === undefined) targetStart = 0;
  else checkOffset(targetStart, 'targetStart');
  if (targetEnd === undefined) targetEnd = target.length;
  else checkOffset(targetEnd, 'targetEnd', target.length);
  if (sourceStart === undefined) sourceStart = 0;
  else checkOffset(sourceStart, 'sourceStart');
  if (sourceEnd === undefined) sourceEnd = this.length;
  else checkOffset(sourceEnd, 'sourceEnd', this.length);
  if (sourceStart >= sourceEnd) return targetStart >= targetEnd ? 0 : -1;
  if (targetStart >= targetEnd) return 1;
  return compareBytes(this, target, sourceStart, sourceEnd, targetStart, targetEnd);
};

// Node's toInteger: a safe integer, floored; anything else is `defaultVal`.
function toInteger(n, defaultVal) {
  n = +n;
  if (!Number.isNaN(n) && n >= Number.MIN_SAFE_INTEGER && n <= Number.MAX_SAFE_INTEGER) {
    return n % 1 === 0 ? n : Math.floor(n);
  }
  return defaultVal;
}

Buffer.prototype.copy = function copy(target, targetStart, sourceStart, sourceEnd) {
  const source = this;
  if (!ArrayBuffer.isView(source)) throw new ERR_INVALID_ARG_TYPE('source', ['Buffer', 'Uint8Array'], source);
  if (!ArrayBuffer.isView(target)) throw new ERR_INVALID_ARG_TYPE('target', ['Buffer', 'Uint8Array'], target);
  if (targetStart === undefined) {
    targetStart = 0;
  } else {
    targetStart = Number.isInteger(targetStart) ? targetStart : toInteger(targetStart, 0);
    if (targetStart < 0) throw new ERR_OUT_OF_RANGE('targetStart', '>= 0', targetStart);
  }
  if (sourceStart === undefined) {
    sourceStart = 0;
  } else {
    sourceStart = Number.isInteger(sourceStart) ? sourceStart : toInteger(sourceStart, 0);
    if (sourceStart < 0 || sourceStart > source.byteLength) {
      throw new ERR_OUT_OF_RANGE('sourceStart', `>= 0 && <= ${source.byteLength}`, sourceStart);
    }
  }
  if (sourceEnd === undefined) {
    sourceEnd = source.byteLength;
  } else {
    sourceEnd = Number.isInteger(sourceEnd) ? sourceEnd : toInteger(sourceEnd, 0);
    if (sourceEnd < 0) throw new ERR_OUT_OF_RANGE('sourceEnd', '>= 0', sourceEnd);
  }
  if (targetStart >= target.byteLength || sourceStart >= sourceEnd) return 0;
  if (sourceEnd - sourceStart > target.byteLength - targetStart) sourceEnd = sourceStart + target.byteLength - targetStart;
  let nb = sourceEnd - sourceStart;
  const sourceLen = source.byteLength - sourceStart;
  if (nb > sourceLen) nb = sourceLen;
  if (nb <= 0) return 0;
  const from = new Uint8Array(source.buffer, source.byteOffset + sourceStart, nb);
  new Uint8Array(target.buffer, target.byteOffset, target.byteLength).set(from, targetStart);
  return nb;
};

// Buffer.from of anything but a string, as Node checks and converts it (lib/buffer.js `from`,
// `fromArrayBuffer`, `fromObject`); the package makes the copies.
const { isAnyArrayBuffer } = require('util/types');
const fromString = Buffer.from;
function fromArrayBuffer(obj, byteOffset, length) {
  if (byteOffset === undefined) {
    byteOffset = 0;
  } else {
    byteOffset = +byteOffset;
    if (Number.isNaN(byteOffset)) byteOffset = 0;
  }
  const maxLength = obj.byteLength - byteOffset;
  if (maxLength < 0) throw new ERR_BUFFER_OUT_OF_BOUNDS('offset');
  if (length === undefined) {
    length = maxLength;
  } else {
    length = +length;
    if (length > 0) {
      if (length > maxLength) throw new ERR_BUFFER_OUT_OF_BOUNDS('length');
    } else {
      length = 0;
    }
  }
  return Reflect.apply(originalFrom, Buffer, [obj, byteOffset, length]);
}
function fromObject(obj) {
  if (obj.length !== undefined || isAnyArrayBuffer(obj.buffer)) {
    if (typeof obj.length !== 'number') return Buffer.alloc(0);
    return Reflect.apply(originalFrom, Buffer, [obj]);
  }
  if (obj.type === 'Buffer' && Array.isArray(obj.data)) return Reflect.apply(originalFrom, Buffer, [obj.data]);
  return undefined;
}
Buffer.from = function from(value, encodingOrOffset, length) {
  if (typeof value === 'string') return Reflect.apply(fromString, this, [value, encodingOrOffset]);
  if (typeof value === 'object' && value !== null) {
    if (isAnyArrayBuffer(value)) return fromArrayBuffer(value, encodingOrOffset, length);
    const valueOf = value.valueOf && value.valueOf();
    if (valueOf != null && valueOf !== value && (typeof valueOf === 'string' || typeof valueOf === 'object')) {
      return from(valueOf, encodingOrOffset, length);
    }
    const b = fromObject(value);
    if (b) return b;
    if (typeof value[Symbol.toPrimitive] === 'function') {
      const primitive = value[Symbol.toPrimitive]('string');
      if (typeof primitive === 'string') return Reflect.apply(fromString, this, [primitive, encodingOrOffset]);
    }
  }
  throw new ERR_INVALID_ARG_TYPE('first argument', ['string', 'Buffer', 'ArrayBuffer', 'Array', 'Array-like Object'], value);
};

// Buffer() as a function or with `new` (deprecated, DEP0005), as Node's: a number is a size
// (Buffer.alloc), anything else goes to Buffer.from. The exported Buffer is the package's
// function behind this Proxy, so statics and the prototype are the package's.
function nodeBuffer(arg, encodingOrOffset, length) {
  if (typeof arg === 'number') {
    if (typeof encodingOrOffset === 'string') throw new ERR_INVALID_ARG_TYPE('string', 'string', arg);
    return Buffer.alloc(arg);
  }
  return Buffer.from(arg, encodingOrOffset, length);
}
// SlowBuffer(size) (deprecated), with Node's size check.
function SlowBuffer(size) {
  validateNumber(size, 'size', 0, kMaxLength);
  return Buffer.allocUnsafeSlow(size);
}

const ExportedBuffer = new Proxy(Buffer, {
  apply(target, thisArg, args) {
    return nodeBuffer(...args);
  },
  construct(target, args) {
    return nodeBuffer(...args);
  },
});
Object.defineProperty(Buffer.prototype, 'constructor', {
  value: ExportedBuffer, writable: true, enumerable: false, configurable: true,
});

// Node's util.inspect output: `<Buffer 68 69 ... 10 more bytes>`, then any extra own properties.
// Adapted from Node v24.22.3 lib/buffer.js `Buffer.prototype[customInspectSymbol]` (MIT, see
// js/LICENSES-node.md).
const customInspectSymbol = Symbol.for('nodejs.util.inspect.custom');
Buffer.prototype[customInspectSymbol] = function inspect(recurseTimes, ctx) {
  const max = module.exports.INSPECT_MAX_BYTES;
  const actualMax = Math.min(max, this.length);
  const remaining = this.length - max;
  let str = ops.textDecode(this.subarray(0, actualMax), 'hex').replace(/(.{2})/g, '$1 ').trim();
  if (remaining > 0) str += ` ... ${remaining} more byte${remaining > 1 ? 's' : ''}`;
  if (ctx) {
    let extras = false;
    const obj = { __proto__: null };
    for (const key of Reflect.ownKeys(this)) {
      if (typeof key === 'string' && /^(0|[1-9][0-9]*)$/.test(key)) continue;
      if (!ctx.showHidden && !Object.prototype.propertyIsEnumerable.call(this, key)) continue;
      extras = true;
      obj[key] = this[key];
    }
    if (extras) {
      if (this.length !== 0) str += ', ';
      const { inspect } = require('internal/util/inspect');
      str += inspect(obj, { ...ctx, breakLength: Infinity, compact: true }).slice(27, -2);
    }
  }
  return `<${this.constructor.name} ${str}>`;
};

// SpiderMonkey's longest string.
const kStringMaxLength = 2 ** 30 - 2;

module.exports = {
  ...vendored,
  Buffer: ExportedBuffer,
  SlowBuffer,
  atob,
  btoa,
  Blob,
  File,
  kStringMaxLength,
  constants: { MAX_LENGTH: vendored.kMaxLength, MAX_STRING_LENGTH: kStringMaxLength },
};
