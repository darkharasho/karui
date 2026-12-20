'use strict';

// The body of a Request or Response (the Fetch Standard's body mixin).
//
// A body is `{ stream, source }`: a byte ReadableStream, and the bytes it was made from when they
// are known (a string, buffer, Blob, URLSearchParams or FormData; `null` for a stream), which a
// request sends as they are.
//
//   extractBody(object)       - { body, type }: the body of `object` and the Content-Type it
//                               implies (`null` when none);
//   bytesBody(bytes)          - a body over `bytes`;
//   streamBody(stream)        - a body over a ReadableStream;
//   isUnusable(body)          - whether it was read (or is being read);
//   cloneBody(body)           - tees the stream: returns the clone's body and replaces `body`'s;
//   consumeBytes(body)        - all of its bytes (a Uint8Array), reading the stream;
//   addBodyMethods(Class, getBody, getHeaders)
//                             - bodyUsed, arrayBuffer, blob, bytes, formData, json and text on
//                               Class.prototype.

const { Blob, blobBytes } = require('internal/web/blob');
const { FormData, encodeMultipart, parseMultipart, parseUrlencoded } = require('internal/web/form_data');
const { TextEncoder, TextDecoder } = require('internal/web/text');
const { URLSearchParams } = require('internal/web/url');

function streams() {
  return require('internal/web/streams');
}

function bytesBody(bytes) {
  const { ReadableStream } = streams();
  const stream = new ReadableStream({
    type: 'bytes',
    start(controller) {
      if (bytes.length > 0) controller.enqueue(bytes.slice());
      controller.close();
    },
  });
  return { stream, source: bytes };
}

function streamBody(stream) {
  return { stream, source: null };
}

function isUnusable(body) {
  // `_disturbed` is the vendored web-streams-polyfill's [[disturbed]] slot.
  return body !== null && (body.stream._disturbed === true || body.stream.locked);
}

function extractBody(object) {
  const { ReadableStream } = streams();
  if (object instanceof ReadableStream) {
    if (object._disturbed === true || object.locked) {
      throw new TypeError('Response body object should not be disturbed or locked');
    }
    return { body: streamBody(object), type: null };
  }
  if (typeof object === 'string') {
    return { body: bytesBody(new TextEncoder().encode(object)), type: 'text/plain;charset=UTF-8' };
  }
  if (object instanceof URLSearchParams) {
    return {
      body: bytesBody(new TextEncoder().encode(`${object}`)),
      type: 'application/x-www-form-urlencoded;charset=UTF-8',
    };
  }
  if (object instanceof ArrayBuffer) return { body: bytesBody(new Uint8Array(object.slice(0))), type: null };
  if (ArrayBuffer.isView(object)) {
    const copy = new Uint8Array(object.buffer.slice(object.byteOffset, object.byteOffset + object.byteLength));
    return { body: bytesBody(copy), type: null };
  }
  if (object instanceof Blob) {
    return { body: bytesBody(blobBytes(object)), type: object.type === '' ? null : object.type };
  }
  if (object instanceof FormData) {
    const { bytes, boundary } = encodeMultipart(object);
    return { body: bytesBody(bytes), type: `multipart/form-data; boundary=${boundary}` };
  }
  return { body: bytesBody(new TextEncoder().encode(`${object}`)), type: 'text/plain;charset=UTF-8' };
}

function cloneBody(body) {
  const [a, b] = body.stream.tee();
  body.stream = a;
  return { stream: b, source: body.source };
}

async function consumeBytes(body) {
  if (body === null) return new Uint8Array(0);
  if (isUnusable(body)) throw new TypeError('Body is unusable: Body has already been read');
  const reader = body.stream.getReader();
  const chunks = [];
  let size = 0;
  for (;;) {
    const { done, value } = await reader.read();
    if (done) break;
    if (!(value instanceof Uint8Array)) throw new TypeError('Received non-Uint8Array chunk');
    chunks.push(value);
    size += value.length;
  }
  if (chunks.length === 1) return chunks[0];
  const bytes = new Uint8Array(size);
  let at = 0;
  for (const chunk of chunks) {
    bytes.set(chunk, at);
    at += chunk.length;
  }
  return bytes;
}

// The essence of a MIME type: `type/subtype`, lower-cased, without parameters.
function essence(type) {
  return type === null ? '' : type.split(';')[0].trim().toLowerCase();
}

function addBodyMethods(Class, getBody, getHeaders) {
  const methods = {
    get bodyUsed() {
      const body = getBody(this);
      return body !== null && body.stream._disturbed === true;
    },
    async arrayBuffer() {
      const bytes = await consumeBytes(getBody(this));
      return bytes.byteOffset === 0 && bytes.byteLength === bytes.buffer.byteLength ? bytes.buffer : bytes.slice().buffer;
    },
    async blob() {
      const bytes = await consumeBytes(getBody(this));
      return new Blob([bytes], { type: getHeaders(this).get('content-type') ?? '' });
    },
    async bytes() {
      const bytes = await consumeBytes(getBody(this));
      return bytes.byteOffset === 0 && bytes.byteLength === bytes.buffer.byteLength ? bytes : bytes.slice();
    },
    async formData() {
      const bytes = await consumeBytes(getBody(this));
      const type = getHeaders(this).get('content-type');
      const mime = essence(type);
      if (mime === 'multipart/form-data') {
        const boundary = /;\s*boundary=("?)([^";]+)\1/i.exec(type)?.[2];
        if (boundary === undefined) throw new TypeError('Failed to parse body as FormData.');
        return parseMultipart(bytes, boundary);
      }
      if (mime === 'application/x-www-form-urlencoded') {
        return parseUrlencoded(new TextDecoder().decode(bytes));
      }
      throw new TypeError('Content-Type was not one of "multipart/form-data" or "application/x-www-form-urlencoded".');
    },
    async json() {
      return JSON.parse(new TextDecoder().decode(await consumeBytes(getBody(this))));
    },
    async text() {
      return new TextDecoder().decode(await consumeBytes(getBody(this)));
    },
  };
  for (const key of Reflect.ownKeys(methods)) {
    const desc = Object.getOwnPropertyDescriptor(methods, key);
    desc.enumerable = true;
    Object.defineProperty(Class.prototype, key, desc);
  }
}

module.exports = {
  extractBody,
  bytesBody,
  streamBody,
  isUnusable,
  cloneBody,
  consumeBytes,
  addBodyMethods,
};
