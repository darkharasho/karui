'use strict';
// Buffer's argument checks and errors are Node's (ERR_OUT_OF_RANGE, ERR_INVALID_ARG_TYPE,
// ERR_BUFFER_OUT_OF_BOUNDS), not the buffer package's. (Node's test-buffer-read*.js,
// test-buffer-write*.js, test-buffer-compare*.js, test-buffer-copy.js, test-buffer-equals.js,
// test-buffer-no-negative-allocation.js, test-buffer-over-max-length.js.)
const b = Buffer.from([1, 2, 3, 4, 5, 6, 7, 8]);
const u8 = new Uint8Array([1, 2, 3]);
const cases = [
  ['readUInt8(8)', () => b.readUInt8(8)],
  ['readUInt32LE(5)', () => b.readUInt32LE(5)],
  ['readInt16BE("1")', () => b.readInt16BE('1')],
  ['readUInt16LE(1.5)', () => b.readUInt16LE(1.5)],
  ['readUIntLE(0, 7)', () => b.readUIntLE(0, 7)],
  ['readIntBE("", 2)', () => b.readIntBE('', 2)],
  ['readDoubleLE(1)', () => b.readDoubleLE(1)],
  ['readFloatBE(NaN)', () => b.readFloatBE(NaN)],
  ['empty readInt8()', () => Buffer.alloc(0).readInt8()],
  ['writeUInt8(256)', () => b.writeUInt8(256)],
  ['writeInt16LE(-40000)', () => b.writeInt16LE(-40000)],
  ['writeUInt32BE(1, 6)', () => b.writeUInt32BE(1, 6)],
  ['writeDoubleBE(1, 1)', () => b.writeDoubleBE(1, 1)],
  ['writeFloatLE on Uint8Array', () => Buffer.prototype.writeFloatLE.call(new Uint8Array(4), 1.5, 0)],
  ['writeBigInt64LE(2n**63n)', () => b.writeBigInt64LE(2n ** 63n)],
  ['compare(b, "abc")', () => Buffer.compare(b, 'abc')],
  ['compare(b, u8)', () => Buffer.compare(b, u8)],
  ['b.compare(u8, 0, 2)', () => b.compare(u8, 0, 2)],
  ['b.compare(u8, -1)', () => b.compare(u8, -1)],
  ['b.compare(u8, 0, 9)', () => b.compare(u8, 0, 9)],
  ['b.compare("x")', () => b.compare('x')],
  ['b.equals(u8)', () => b.equals(u8)],
  ['b.equals("x")', () => b.equals('x')],
  ['b.copy("x")', () => b.copy('x')],
  ['b.copy(u8, -1)', () => b.copy(u8, -1)],
  ['b.copy(u8, 0, 9)', () => b.copy(u8, 0, 9)],
  ['b.copy(u8, 1, 2)', () => [b.copy(u8, 1, 2), [...u8]]],
  ['b.copy(u8, "1")', () => b.copy(u8, '1')],
];
for (const [name, fn] of cases) {
  try {
    console.log(name, '->', fn());
  } catch (e) {
    console.log(name, '!', e.name, e.code, e.message);
  }
}
// The largest size differs (buffer.kMaxLength), so the message isn't printed.
for (const [name, fn] of [
  ['alloc(-1)', () => Buffer.alloc(-1)],
  ['alloc("1")', () => Buffer.alloc('1')],
  ['allocUnsafe(kMaxLength + 1)', () => Buffer.allocUnsafe(require('buffer').kMaxLength + 1)],
  ['allocUnsafeSlow(-8)', () => Buffer.allocUnsafeSlow(-8)],
]) {
  try {
    console.log(name, '->', fn().length);
  } catch (e) {
    console.log(name, '!', e.name, e.code);
  }
}
console.log(b.readUInt32BE(0), b.readInt8(7), b.readDoubleBE(0), b.readBigUInt64LE(0));
const w = Buffer.alloc(8);
console.log(w.writeUInt16LE(0x1234, 1), w.writeFloatBE(1.5, 3), [...w]);
