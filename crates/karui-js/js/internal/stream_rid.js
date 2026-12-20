'use strict';

// Node streams over the byte-stream resources of src/ops/io.rs (a child's stdio pipes, sockets,
// http request bodies):
//
//   readableFromRid(rid)  - a Readable whose _read is `ops.ioRead(rid, 65536)`: a Uint8Array,
//                           pushed as a Buffer, or null at the end. It starts reading at once.
//   writableFromRid(rid)  - a Writable whose _write is `ops.ioWrite(rid, bytes)`; ending it
//                           closes the resource, which the other end sees as EOF
//
// The pieces are exported too, for streams of other shapes (net.Socket, http's IncomingMessage):
// readFromRid(stream, rid, closeAtEnd) is a _read, writeToRid(rid, chunk, encoding, callback) a
// _write, and closeRid(stream, rid) closes the resource once per stream (until reopenRid(stream),
// for a socket that connects again).
//
// Destroying either closes the resource with `ops.ioClose(rid)`. Both have `ref()` and `unref()`,
// as Node's pipe sockets do: an unref'd readable does not keep the process alive while it waits
// for data. A Readable only reads while it is flowing or below its high-water mark, so a paused
// stream with a full buffer, like a paused libuv handle, does not keep the process alive either.

const { ops } = internal;
const { requireBuiltin } = require('internal/loader');
const { Readable, Writable } = requireBuiltin('stream');
const { Buffer } = requireBuiltin('buffer');
const { errnoException } = require('internal/errors');

const kChunk = 65536;
const kClosed = Symbol('kClosed');

function closeRid(stream, rid) {
  if (stream[kClosed]) return;
  stream[kClosed] = true;
  try {
    ops.ioClose(rid);
  } catch {
    // Already closed by the other side's wrapper.
  }
}

function reopenRid(stream) {
  stream[kClosed] = false;
}

function initRid(stream, rid) {
  stream[kClosed] = false;
  addRef(stream, rid);
}

function addRef(stream, rid) {
  stream.ref = function ref() {
    if (!this[kClosed]) ops.ioRef(rid, true);
    return this;
  };
  stream.unref = function unref() {
    if (!this[kClosed]) ops.ioRef(rid, false);
    return this;
  };
}

// `closeAtEnd`: whether the end of the data closes the resource. A socket's does not: its
// writing side may still be in use, and destroying the socket closes it.
function readFromRid(stream, rid, closeAtEnd = true) {
  if (stream[kClosed]) return;
  ops.ioRead(rid, kChunk).then(
    (bytes) => {
      if (stream.destroyed) return;
      if (bytes === null) {
        if (closeAtEnd) closeRid(stream, rid);
        // As Node's onStreamRead: the read(0) emits 'end' even if nothing consumes data.
        stream.push(null);
        stream.read(0);
      } else {
        stream.push(Buffer.from(bytes.buffer, bytes.byteOffset, bytes.byteLength));
      }
    },
    (err) => {
      if (!stream.destroyed) stream.destroy(errnoException(err, 'read'));
    },
  );
}

function writeToRid(rid, chunk, encoding, callback) {
  if (typeof chunk === 'string') chunk = Buffer.from(chunk, encoding);
  ops.ioWrite(rid, chunk).then(
    () => callback(),
    (err) => callback(errnoException(err, 'write')),
  );
}

function readableFromRid(rid, options = undefined) {
  const stream = new Readable({
    ...options,
    read() {
      readFromRid(this, rid);
    },
    destroy(err, callback) {
      closeRid(this, rid);
      callback(err);
    },
  });
  initRid(stream, rid);
  // Start reading at once, as a net.Socket over a handle does: data is buffered up to the
  // high-water mark even with no 'data' listener yet.
  stream.read(0);
  return stream;
}

function writableFromRid(rid, options = undefined) {
  const stream = new Writable({
    ...options,
    write(chunk, encoding, callback) {
      writeToRid(rid, chunk, encoding, callback);
    },
    final(callback) {
      closeRid(this, rid);
      callback();
    },
    destroy(err, callback) {
      closeRid(this, rid);
      callback(err);
    },
  });
  initRid(stream, rid);
  return stream;
}

module.exports = { readableFromRid, writableFromRid, readFromRid, writeToRid, closeRid, reopenRid };
