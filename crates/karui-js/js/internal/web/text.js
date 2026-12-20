'use strict';

// TextEncoder and TextDecoder (WHATWG Encoding, `utf-8` and `utf-16le`) on the text ops
// (src/ops/text.rs), and `normalizeEncoding`, Node's Buffer encoding names.

const { ops } = internal;
const { coded, invalidArgType } = require('internal/errors');

// Node's Buffer encoding name for `encoding` (`undefined`, `null` and '' mean utf8), or undefined
// for one it does not know.
function normalizeEncoding(encoding) {
  if (encoding === undefined || encoding === null || encoding === '' || encoding === 'utf8' || encoding === 'utf-8') {
    return 'utf8';
  }
  switch (`${encoding}`.toLowerCase()) {
    case 'utf8':
    case 'utf-8':
      return 'utf8';
    case 'hex':
      return 'hex';
    case 'base64':
      return 'base64';
    case 'base64url':
      return 'base64url';
    case 'latin1':
    case 'binary':
      return 'latin1';
    case 'ascii':
      return 'ascii';
    case 'ucs2':
    case 'ucs-2':
    case 'utf16le':
    case 'utf-16le':
      return 'utf16le';
    default:
      return undefined;
  }
}

// The bytes of `string` in `encoding`, a name normalizeEncoding returned. `latin1` and `ascii`
// keep the low byte of each UTF-16 code unit and `utf16le` each unit, lone surrogates included,
// so they are done here; the rest go through the text op.
function encodeString(string, encoding) {
  if (encoding === 'latin1' || encoding === 'ascii') {
    const bytes = new Uint8Array(string.length);
    for (let i = 0; i < string.length; i++) bytes[i] = string.charCodeAt(i);
    return bytes;
  }
  if (encoding === 'utf16le') {
    const bytes = new Uint8Array(string.length * 2);
    for (let i = 0; i < string.length; i++) {
      const unit = string.charCodeAt(i);
      bytes[2 * i] = unit & 0xff;
      bytes[2 * i + 1] = unit >> 8;
    }
    return bytes;
  }
  return ops.textEncode(string, encoding);
}

// The bytes `input` views, as a Uint8Array over the same memory. A detached buffer has none, as
// in Node.
function bytesOf(input, name) {
  if (input instanceof ArrayBuffer || (typeof SharedArrayBuffer === 'function' && input instanceof SharedArrayBuffer)) {
    return input.detached ? new Uint8Array(0) : new Uint8Array(input);
  }
  if (ArrayBuffer.isView(input)) {
    if (input.buffer.detached) return new Uint8Array(0);
    return new Uint8Array(input.buffer, input.byteOffset, input.byteLength);
  }
  throw invalidArgType(name, 'an instance of ArrayBuffer, Buffer, TypedArray, or DataView', input);
}

class TextEncoder {
  get encoding() {
    return 'utf-8';
  }

  encode(input = '') {
    return ops.textEncode(`${input}`, 'utf8');
  }

  // Writes as many whole characters of `source` as fit in `destination`.
  encodeInto(source, destination) {
    if (!(destination instanceof Uint8Array)) throw invalidArgType('dest', 'an instance of Uint8Array', destination);
    const text = `${source}`;
    let read = 0;
    let written = 0;
    const capacity = destination.length;
    for (let i = 0; i < text.length; ) {
      let code = text.charCodeAt(i);
      let units = 1;
      if (code >= 0xd800 && code <= 0xdbff && i + 1 < text.length) {
        const low = text.charCodeAt(i + 1);
        if (low >= 0xdc00 && low <= 0xdfff) {
          code = 0x10000 + ((code - 0xd800) << 10) + (low - 0xdc00);
          units = 2;
        }
      }
      // A lone surrogate is written as U+FFFD.
      if (units === 1 && code >= 0xd800 && code <= 0xdfff) code = 0xfffd;
      const size = code < 0x80 ? 1 : code < 0x800 ? 2 : code < 0x10000 ? 3 : 4;
      if (written + size > capacity) break;
      if (size === 1) {
        destination[written] = code;
      } else if (size === 2) {
        destination[written] = 0xc0 | (code >> 6);
        destination[written + 1] = 0x80 | (code & 0x3f);
      } else if (size === 3) {
        destination[written] = 0xe0 | (code >> 12);
        destination[written + 1] = 0x80 | ((code >> 6) & 0x3f);
        destination[written + 2] = 0x80 | (code & 0x3f);
      } else {
        destination[written] = 0xf0 | (code >> 18);
        destination[written + 1] = 0x80 | ((code >> 12) & 0x3f);
        destination[written + 2] = 0x80 | ((code >> 6) & 0x3f);
        destination[written + 3] = 0x80 | (code & 0x3f);
      }
      written += size;
      read += units;
      i += units;
    }
    return { read, written };
  }

  get [Symbol.toStringTag]() {
    return 'TextEncoder';
  }
}

const UTF8_LABELS = ['unicode-1-1-utf-8', 'unicode11utf8', 'unicode20utf8', 'utf-8', 'utf8', 'x-unicode20utf8'];
const UTF16LE_LABELS = ['csunicode', 'iso-10646-ucs-2', 'ucs-2', 'unicode', 'unicodefeff', 'utf-16', 'utf-16le'];

function encodingForLabel(label) {
  const name = `${label}`.trim().toLowerCase();
  if (UTF8_LABELS.includes(name)) return 'utf-8';
  if (UTF16LE_LABELS.includes(name)) return 'utf-16le';
  throw coded(RangeError, 'ERR_ENCODING_NOT_SUPPORTED', `The "${label}" encoding is not supported`);
}

// How many bytes at the end of `bytes` start a character that is not complete yet.
function incompleteTail(bytes, encoding) {
  const n = bytes.length;
  if (encoding === 'utf-16le') {
    let keep = n % 2;
    // A high surrogate waits for its low half.
    if (n - keep >= 2) {
      const unit = bytes[n - keep - 2] | (bytes[n - keep - 1] << 8);
      if (unit >= 0xd800 && unit <= 0xdbff) keep += 2;
    }
    return keep;
  }
  for (let back = 1; back <= Math.min(3, n); back++) {
    const byte = bytes[n - back];
    if ((byte & 0xc0) === 0x80) continue;
    let size = 1;
    if (byte >= 0xc2 && byte <= 0xdf) size = 2;
    else if (byte >= 0xe0 && byte <= 0xef) size = 3;
    else if (byte >= 0xf0 && byte <= 0xf4) size = 4;
    return size > back ? back : 0;
  }
  return 0;
}

class TextDecoder {
  #encoding;
  #fatal;
  #ignoreBOM;
  // Bytes of a character split across `stream` calls, and whether a BOM could still come.
  #pending = new Uint8Array(0);
  #atStart = true;

  constructor(label = 'utf-8', options = {}) {
    this.#encoding = encodingForLabel(label);
    if (options !== null && typeof options !== 'object' && typeof options !== 'function') {
      throw invalidArgType('options', 'object', options);
    }
    this.#fatal = Boolean(options && options.fatal);
    this.#ignoreBOM = Boolean(options && options.ignoreBOM);
  }

  get encoding() {
    return this.#encoding;
  }

  get fatal() {
    return this.#fatal;
  }

  get ignoreBOM() {
    return this.#ignoreBOM;
  }

  decode(input = undefined, options = {}) {
    let bytes = input === undefined ? new Uint8Array(0) : bytesOf(input, 'input');
    const stream = Boolean(options && options.stream);
    if (this.#pending.length > 0) {
      const joined = new Uint8Array(this.#pending.length + bytes.length);
      joined.set(this.#pending);
      joined.set(bytes, this.#pending.length);
      bytes = joined;
      this.#pending = new Uint8Array(0);
    }
    if (stream) {
      const keep = incompleteTail(bytes, this.#encoding);
      if (keep > 0) {
        this.#pending = bytes.slice(bytes.length - keep);
        bytes = bytes.subarray(0, bytes.length - keep);
      }
    }
    const ignoreBOM = this.#ignoreBOM || !this.#atStart;
    let text;
    try {
      text = ops.textDecoderDecode(bytes, this.#encoding, this.#fatal, ignoreBOM);
    } catch (raw) {
      this.#pending = new Uint8Array(0);
      this.#atStart = true;
      throw coded(TypeError, raw.code, raw.message);
    }
    this.#atStart = stream ? this.#atStart && bytes.length === 0 : true;
    return text;
  }

  get [Symbol.toStringTag]() {
    return 'TextDecoder';
  }
}

module.exports = { TextEncoder, TextDecoder, normalizeEncoding, encodeString };
