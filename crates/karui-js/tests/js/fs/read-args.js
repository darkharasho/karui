'use strict';
// fs.read and fs.readSync check their arguments in Node's order, with Node's errors.
// (Node's test-fs-read-type.js.)
const fs = require('fs');

const fd = fs.openSync(__filename, 'r');
const buf = () => Buffer.alloc(4);
const cases = [
  ['read: number for buffer', () => fs.read(fd, 4, 0, 'utf-8', () => {})],
  ['read: no callback', () => fs.read(fd, buf(), 0, 4, 0)],
  ['read: offset -1', () => fs.read(fd, buf(), -1, 4, 0, () => {})],
  ['read: offset NaN', () => fs.read(fd, buf(), NaN, 4, 0, () => {})],
  ['read: length -1', () => fs.read(fd, buf(), 0, -1, 0, () => {})],
  ['read: length 5', () => fs.read(fd, buf(), 0, 5, 0, () => {})],
  ['read: position true', () => fs.read(fd, buf(), 0, 4, true, () => {})],
  ['read: position ""', () => fs.read(fd, buf(), 0, 4, '', () => {})],
  ['read: position 0.5', () => fs.read(fd, buf(), 0, 4, 0.5, () => {})],
  ['read: position 2**53', () => fs.read(fd, buf(), 0, 4, 2 ** 53, () => {})],
  ['read: position 2n**63n', () => fs.read(fd, buf(), 0, 4, 2n ** 63n, () => {})],
  ['readSync: number for buffer', () => fs.readSync(fd, 4, 0, 'utf-8')],
  ['readSync: length -1', () => fs.readSync(fd, buf(), 0, -1, 0)],
  ['readSync: position {}', () => fs.readSync(fd, buf(), 0, 4, {})],
  ['readSync: empty buffer', () => fs.readSync(fd, Buffer.alloc(0), 0, 1, 0)],
];
for (const [name, fn] of cases) {
  try {
    fn();
    console.log(name, 'ok');
  } catch (e) {
    console.log(name, e.name, e.code, e.message);
  }
}
console.log('readSync length 0:', fs.readSync(fd, buf(), 0, 0, 0));
console.log('readSync 0n:', fs.readSync(fd, buf(), 0, 4, 0n));
fs.read(fd, buf(), 0, 4, 0n, (err, n, b) => {
  console.log('read 0n:', err, n, b.toString());
  fs.closeSync(fd);
});
