'use strict';
// The values the codec is checked on, as factories (every call makes a fresh value), and the
// values it must refuse. Run by check-node.mjs under Node and under karui-node.

const shared = () => {
  const inner = { n: 1 };
  return { a: inner, b: inner, list: [inner, inner] };
};
const selfCycle = () => {
  const o = { name: 'loop' };
  o.self = o;
  return o;
};
const mutualCycle = () => {
  const a = { name: 'a' };
  const b = { name: 'b', a };
  a.b = b;
  return [a, b];
};
const protoKey = () => JSON.parse('{"__proto__": {"polluted": true}, "x": 1}');
const sparse = () => {
  const a = [1, , 3];
  a[10] = 'ten';
  return a;
};
const bigBytes = () => {
  const bytes = new Uint8Array(1024 * 1024);
  for (let i = 0; i < bytes.length; i++) bytes[i] = (i * 31 + 7) & 255;
  return bytes;
};
const offsetView = () => {
  const buffer = new ArrayBuffer(32);
  new Uint8Array(buffer).forEach((_, i, a) => {
    a[i] = i;
  });
  return new Uint16Array(buffer, 4, 8);
};
const sharedBuffer = () => {
  const buffer = new ArrayBuffer(16);
  return { a: new Uint8Array(buffer, 0, 8), b: new Uint8Array(buffer, 8, 8), buffer };
};
const error = (Type, message, extra) => () => {
  const e = new Type(message, extra);
  return e;
};

const corpus = {
  null: () => null,
  undefined: () => undefined,
  true: () => true,
  false: () => false,
  zero: () => 0,
  negativeZero: () => -0,
  integer: () => 42,
  float: () => 3.14159,
  huge: () => 1.7976931348623157e308,
  nan: () => NaN,
  infinity: () => Infinity,
  negativeInfinity: () => -Infinity,
  bigint: () => 123456789012345678901234567890n,
  negativeBigint: () => -5n,
  string: () => 'héllo wörld   \u{1F600}',
  emptyString: () => '',
  loneSurrogates: () => 'a\ud800b\udfffc',
  object: () => ({ a: 1, b: 'two', c: [3], d: { e: null } }),
  objectWithUndefined: () => ({ a: undefined, b: 1 }),
  array: () => [1, 'a', null, undefined, [2]],
  sparseArray: sparse,
  arrayWithProps: () => Object.assign([1, 2], { extra: 'x' }),
  emptyObject: () => ({}),
  emptyArray: () => [],
  protoKey,
  sharedReference: shared,
  selfCycle,
  mutualCycle,
  date: () => new Date(1700000000123),
  invalidDate: () => new Date(NaN),
  regexp: () => /a+(b)?/gimsu,
  map: () => new Map([[1, 'a'], ['k', { v: 1 }], [NaN, undefined]]),
  set: () => new Set([1, 'a', { v: 1 }]),
  mapWithObjectKeys: () => {
    const key = { k: 1 };
    return new Map([[key, key]]);
  },
  arrayBuffer: () => Uint8Array.of(1, 2, 3, 250).buffer,
  uint8: () => Uint8Array.of(0, 1, 2, 255),
  float64: () => Float64Array.of(1.5, -0, NaN, Infinity),
  bigInt64: () => BigInt64Array.of(-1n, 2n),
  dataView: () => new DataView(Uint8Array.of(1, 2, 3, 4, 5).buffer, 1, 3),
  offsetView,
  sharedBuffer,
  bigBytes,
  emptyTyped: () => new Uint8Array(0),
  nodeBuffer: () => (typeof Buffer === 'function' ? Buffer.from('buffer text') : Uint8Array.of(1)),
  error: error(Error, 'plain'),
  typeError: error(TypeError, 'wrong type'),
  errorWithCause: () => new Error('outer', { cause: new RangeError('inner') }),
  numberObject: () => Object(5),
  stringObject: () => Object('s'),
  booleanObject: () => Object(false),
  nested: () => ({ list: [new Map([[1, new Set([new Date(0)])]])], when: new Date(5) }),
};

// Each must throw `An object could not be cloned.` from encode (structuredClone throws too).
const refused = {
  function: () => () => 1,
  functionInObject: () => ({ f() {} }),
  symbol: () => Symbol('s'),
  promise: () => Promise.resolve(1),
  weakMap: () => new WeakMap(),
};

module.exports = { corpus, refused };
