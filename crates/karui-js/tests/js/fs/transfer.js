'use strict';

// A readFileSync result's ArrayBuffer can be transferred, and repeated large reads stay within
// bounded memory.

const fs = require('fs');
const path = require('path');
const { makeTmp } = require('./_tmp');

const dir = makeTmp('transfer');
const file = path.join(dir, 'data.bin');
const data = Buffer.alloc(256 * 1024, 'abc');
fs.writeFileSync(file, data);

const b = fs.readFileSync(file);
const moved = structuredClone(b.buffer, { transfer: [b.buffer] });
console.log('transferred:', moved.byteLength >= data.length, b.length, b.buffer.byteLength);
console.log('content:', Buffer.from(moved, b.byteOffset, data.length).equals(data));

const big = path.join(dir, 'big.bin');
fs.writeFileSync(big, Buffer.alloc(16 * 1024 * 1024, 7));
let peak = 0;
for (let i = 0; i < 120; i++) {
  fs.readFileSync(big);
  peak = Math.max(peak, process.memoryUsage().rss);
}
console.log('bounded:', peak < 1024 * 1024 * 1024);
