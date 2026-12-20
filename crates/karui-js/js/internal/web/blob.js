'use strict';

// Blob and File (the File API), held in memory. `blobBytes(blob)` gives the other web modules a
// blob's bytes at once (do not modify them).

const { coded, invalidArgType } = require('internal/errors');
const { TextEncoder, TextDecoder } = require('internal/web/text');

let blobBytes;

// The bytes of a part: a string (as UTF-8), an ArrayBuffer, a view of one, or a Blob.
function partBytes(part) {
  if (part instanceof Blob) return blobBytes(part);
  if (part instanceof ArrayBuffer) return new Uint8Array(part.slice(0));
  if (ArrayBuffer.isView(part)) return new Uint8Array(part.buffer.slice(part.byteOffset, part.byteOffset + part.byteLength));
  return new TextEncoder().encode(`${part}`);
}

// A type is kept, lower-cased, only if it is all printable ASCII.
function normalizeType(type) {
  if (type === undefined) return '';
  type = `${type}`;
  return /^[\x20-\x7e]*$/.test(type) ? type.toLowerCase() : '';
}

// A relative index into `size` bytes, clamped, as slice takes it.
function clampIndex(index, size) {
  index = Math.trunc(Number(index)) || 0;
  return index < 0 ? Math.max(size + index, 0) : Math.min(index, size);
}

function streamOf(bytes) {
  const { ReadableStream } = require('internal/web/streams');
  let offset = 0;
  return new ReadableStream({
    type: 'bytes',
    pull(controller) {
      // In chunks, as Node's blob reader does.
      const end = Math.min(offset + 65536, bytes.length);
      if (end > offset) controller.enqueue(bytes.slice(offset, end));
      offset = end;
      if (offset >= bytes.length) {
        controller.close();
        controller.byobRequest?.respond(0);
      }
    },
  });
}

class Blob {
  #bytes;
  #type;

  static {
    blobBytes = (blob) => blob.#bytes;
  }

  constructor(parts = [], options = undefined) {
    if (parts === null || typeof parts !== 'object' || typeof parts[Symbol.iterator] !== 'function') {
      throw invalidArgType('sources', 'a sequence', parts);
    }
    if (options !== undefined && options !== null && typeof options !== 'object' && typeof options !== 'function') {
      throw invalidArgType('options', 'object', options);
    }
    const chunks = [];
    let size = 0;
    for (const part of parts) {
      const bytes = partBytes(part);
      chunks.push(bytes);
      size += bytes.length;
    }
    const bytes = new Uint8Array(size);
    let at = 0;
    for (const chunk of chunks) {
      bytes.set(chunk, at);
      at += chunk.length;
    }
    this.#bytes = bytes;
    this.#type = normalizeType(options?.type);
  }

  get size() {
    return this.#bytes.length;
  }

  get type() {
    return this.#type;
  }

  slice(start = 0, end = this.#bytes.length, contentType = '') {
    const from = clampIndex(start, this.#bytes.length);
    const to = clampIndex(end, this.#bytes.length);
    return new Blob([this.#bytes.subarray(from, Math.max(from, to))], { type: contentType });
  }

  async text() {
    return new TextDecoder().decode(this.#bytes);
  }

  async arrayBuffer() {
    return this.#bytes.slice().buffer;
  }

  async bytes() {
    return this.#bytes.slice();
  }

  stream() {
    return streamOf(this.#bytes);
  }

  get [Symbol.toStringTag]() {
    return 'Blob';
  }

  [Symbol.for('nodejs.util.inspect.custom')](depth, options, inspect) {
    return `Blob ${inspect({ size: this.size, type: this.type }, options)}`;
  }
}

class File extends Blob {
  #name;
  #lastModified;

  constructor(parts, name, options = undefined) {
    if (arguments.length < 2) {
      throw coded(TypeError, 'ERR_MISSING_ARGS', 'The "fileBits" and "fileName" arguments must be specified');
    }
    super(parts, options);
    this.#name = `${name}`;
    const lastModified = options?.lastModified;
    this.#lastModified = lastModified === undefined ? Date.now() : Math.trunc(Number(lastModified)) || 0;
  }

  get name() {
    return this.#name;
  }

  get lastModified() {
    return this.#lastModified;
  }

  get [Symbol.toStringTag]() {
    return 'File';
  }

  [Symbol.for('nodejs.util.inspect.custom')](depth, options, inspect) {
    return `File ${inspect({ size: this.size, type: this.type, name: this.name, lastModified: this.lastModified }, options)}`;
  }
}

module.exports = { Blob, File, blobBytes, streamOf };
