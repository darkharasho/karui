const { Buffer: RequiredBuffer } = require('buffer');
console.log(RequiredBuffer === Buffer, require('node:buffer').Buffer === Buffer);

const b = Buffer.from('héllo');
console.log(b.length, b.toString('hex'), b.toString('base64'));
console.log(Buffer.from(b.toString('hex'), 'hex').toString(), Buffer.from(b.toString('base64'), 'base64').toString('utf8'));
console.log(Buffer.from('aGk_-w', 'base64url').toString('hex'), Buffer.from([0xfb, 0xff]).toString('base64url'));
console.log(Buffer.from('héllo', 'latin1').toString('hex'), Buffer.from('68c3', 'hex').toString('latin1'));
console.log(Buffer.byteLength('héllo'), Buffer.byteLength('aGk=', 'base64'), Buffer.byteLength('abcd', 'hex'));

console.log(Buffer.concat([Buffer.from('ab'), Buffer.from('cd'), new Uint8Array([101])]).toString());
console.log(Buffer.concat([Buffer.from('abc'), Buffer.from('def')], 4).toString());
console.log(Buffer.alloc(0).length, Buffer.alloc(3, 'ab').toString(), Buffer.alloc(2).toString('hex'));

const n = Buffer.alloc(8);
n.writeUInt32BE(0x01020304, 0);
n.writeUInt32LE(0xdeadbeef, 4);
console.log(n.toString('hex'), n.readUInt32LE(0).toString(16), n.readUInt32BE(4).toString(16));
console.log(n.readInt8(4), n.readUInt16LE(0), n.readDoubleLE(0) !== 0);

console.log(Buffer.compare(Buffer.from('a'), Buffer.from('b')), Buffer.compare(Buffer.from('b'), Buffer.from('a')),
  Buffer.compare(Buffer.from('a'), Buffer.from('a')));
console.log(Buffer.from('abc').equals(Buffer.from('abc')), Buffer.from('abc').compare(Buffer.from('abd')));

const parent = Buffer.from('hello world');
const sub = parent.subarray(0, 5);
sub[0] = 0x48;
console.log(parent.toString(), sub.toString(), parent.slice(6).toString());

console.log(b instanceof Uint8Array, Buffer.isBuffer(b), Buffer.isBuffer(new Uint8Array(1)));
console.log(Object.getPrototypeOf(Buffer.prototype) === Uint8Array.prototype);
console.log(Buffer.from('hello').indexOf('l'), Buffer.from('hello').includes('ell'), Buffer.from('a,b').toString('utf8', 2));
console.log(JSON.stringify(Buffer.from('hi')));
const w = Buffer.alloc(6);
console.log(w.write('héllo', 1), w.toString('hex'));
console.log(Buffer.from(new Uint16Array([1, 2]).buffer).toString('hex'));
console.log(Buffer.isEncoding('utf8'), Buffer.isEncoding('nope'));
console.log(typeof atob, typeof require('buffer').atob, require('buffer').constants.MAX_LENGTH > 0);
