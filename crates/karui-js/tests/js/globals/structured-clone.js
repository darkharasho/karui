const date = new Date(0);
const original = {
  map: new Map([['a', 1], ['b', { c: [2] }]]),
  set: new Set([1, 'two']),
  date,
  bytes: new Uint8Array([1, 2, 3]),
  floats: new Float64Array([1.5]),
  nested: { list: [1, { x: null }], undef: undefined },
  big: 10n,
  re: /a+/gi,
};
original.self = original;
const copy = structuredClone(original);
console.log(copy !== original, copy.self === copy);
console.log(copy.map instanceof Map, copy.map.get('b').c[0], copy.map.get('b') !== original.map.get('b'));
console.log(copy.set instanceof Set, [...copy.set].join(','));
console.log(copy.date instanceof Date, copy.date.getTime(), copy.date !== date);
console.log(copy.bytes instanceof Uint8Array, [...copy.bytes].join(','), copy.bytes.buffer !== original.bytes.buffer);
console.log(copy.floats instanceof Float64Array, copy.floats[0]);
console.log(JSON.stringify(copy.nested), 'undef' in copy.nested, copy.big, String(copy.re));
const buf = structuredClone(Buffer.from('hi'));
console.log(buf instanceof Uint8Array, Buffer.isBuffer(buf), buf.length);

try {
  structuredClone(() => {});
} catch (err) {
  console.log(err.name, err instanceof DOMException);
}
try {
  structuredClone({ f() {} });
} catch (err) {
  console.log(err.name);
}
console.log(structuredClone(1), structuredClone('s'), structuredClone(null));
