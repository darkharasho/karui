'use strict';
// SharedArrayBuffer and Atomics exist, and Buffer works over shared memory, as in Node.
// (Node's test-buffer-sharedarraybuffer.js.)
const sab = new SharedArrayBuffer(8);
const view = new Int32Array(sab);
Atomics.add(view, 0, 5);
console.log(typeof SharedArrayBuffer, typeof Atomics, Atomics.load(view, 0));
const buf = Buffer.from(sab);
view[1] = 0x01020304;
console.log(buf.length, buf.readInt32LE(4).toString(16), Buffer.byteLength(sab));
console.log(Buffer.from({ buffer: sab }).length, Object.prototype.toString.call(sab));
console.log(require('util').types.isSharedArrayBuffer(sab));
