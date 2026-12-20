'use strict';
// Buffer() called as a function, and Buffer.from's argument checks, are Node's.
// (Node's test-buffer-new.js, -no-negative-allocation.js, -over-max-length.js, -arraybuffer.js.)
const { kMaxLength } = require('buffer');
const cases = [
  ['Buffer(42, "utf8")', () => Buffer(42, 'utf8')],
  ['Buffer(-100)', () => Buffer(-100)],
  ['Buffer(kMaxLength + 1)', () => Buffer(kMaxLength + 1)],
  ['SlowBuffer(NaN)', () => require('buffer').SlowBuffer(NaN)],
  ['SlowBuffer(-1)', () => require('buffer').SlowBuffer(-1)],
  ['SlowBuffer(2)', () => require('buffer').SlowBuffer(2).fill(0)],
  ['new Buffer(3)', () => new Buffer(3)],
  ['Buffer("ab")', () => Buffer('ab')],
  ['Buffer(ab, 6)', () => Buffer(new ArrayBuffer(5), 6)],
  ['from(ab, 3, 6)', () => Buffer.from(new ArrayBuffer(5), 3, 6)],
  ['from(ab, Infinity)', () => Buffer.from(new ArrayBuffer(5), Infinity)],
  ['from(ab, "x")', () => Buffer.from(new ArrayBuffer(5), 'x')],
  ['from(ab, 1, -1)', () => Buffer.from(new ArrayBuffer(5), 1, -1)],
  ['from(fake AB)', () => {
    function AB() {}
    Object.setPrototypeOf(AB, ArrayBuffer);
    Object.setPrototypeOf(AB.prototype, ArrayBuffer.prototype);
    return Buffer.from(new AB());
  }],
  ['from({length: "x"})', () => Buffer.from({ length: 'x' })],
  ['from({type: "Buffer", data: [1, 2]})', () => Buffer.from({ type: 'Buffer', data: [1, 2] })],
  ['from(new String("hi"))', () => Buffer.from(new String('hi'))],
  ['from(toPrimitive)', () => Buffer.from({ [Symbol.toPrimitive]: () => 'yo' })],
  ['from(5)', () => Buffer.from(5)],
  ['from({})', () => Buffer.from({})],
];
for (const [name, fn] of cases) {
  try {
    const b = fn();
    console.log(name, '->', b.length, [...b].join(','), b instanceof Buffer, b.constructor === Buffer);
  } catch (e) {
    console.log(name, '!', e.name, e.code, e.code === 'ERR_OUT_OF_RANGE' ? '' : e.message);
  }
}
console.log(Buffer.prototype.constructor === Buffer, Buffer.name, typeof Buffer.from, Buffer.isBuffer(Buffer.alloc(1)));
class Sub extends Buffer {}
console.log(Object.getPrototypeOf(Sub) === Buffer);
