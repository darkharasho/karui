const util = require('util');
const { inspect, format } = util;

// Depth: Node prints [Object] / [Array] past depth 2.
const nested = { a: { b: { c: { d: 1 } } }, arr: [[[[1]]]] };
console.log(inspect(nested));
console.log(inspect(nested, { depth: 0 }), inspect(nested, { depth: Infinity }));
console.log(nested);

// Circular references.
const circ = { name: 'root', list: [] };
circ.self = circ;
circ.list.push(circ, { back: circ.list });
console.log(inspect(circ));
const a = [1];
a.push(a);
console.log(a);

// Maps, Sets, class instances, null prototypes.
console.log(new Map([['a', 1], ['b', 2]]), new Set([1, 'x', [2]]), new Map(), new Set());
console.log(new Map([[{ k: 1 }, new Set([1])]]));
class Foo {
  constructor() {
    this.x = 1;
  }
}
class Bar extends Foo {}
console.log(new Foo(), new Bar(), [new Foo()], Object.create(null), Object.assign(Object.create(null), { q: 1 }));
class Empty {}
console.log(new Empty(), { inner: new Empty() });

// Functions and classes.
function named() {}
const anon = (() => () => {})();
console.log(named, anon, Foo, Bar, class {}, async function af() {}, function* gen() {}, Math.max);
named.extra = 1;
console.log(named, { fn: named });

// Dates, RegExps, Symbols, boxed values, bigints, getters.
console.log(new Date(0), [new Date(86400000)], /ab+c/gi, { re: /x/ });
console.log(Symbol('s'), Symbol(), { [Symbol('k')]: 1, s: Symbol.iterator });
console.log(new Number(3), new String('str'), new Boolean(false), Object(1n), [Object(Symbol('b'))]);
console.log({ get g() { return 1; }, set s(v) {}, get gs() { return 2; }, set gs(v) {} });
console.log(inspect({ get g() { return { n: 1 }; } }, { getters: true }));
const invalid = new Date(NaN);
console.log(invalid);

// Buffers and typed arrays.
console.log(Buffer.from('hello'), new Uint8Array([1, 2, 3]), new Float64Array(2), new ArrayBuffer(3));
console.log(Buffer.alloc(60));
console.log([new Uint8Array(0)], new DataView(new ArrayBuffer(2)));

// Errors with extra properties (stacks replaced so the output does not depend on frames).
const err = new Error('boom');
err.stack = 'Error: boom';
err.code = 'E_BOOM';
err.info = { n: 1 };
console.log(err);
console.log({ e: err });
const te = new TypeError('bad type');
te.stack = 'TypeError: bad type';
console.log([te]);
class MyError extends Error {}
const me = new MyError('mine');
me.stack = 'Error: mine';
console.log(me);
const noStack = new RangeError('r');
noStack.stack = '';
console.log(noStack);

// Line breaking at 80 columns, and arrays of numbers grouped.
console.log({ alpha: 'aaaaaaaaaaaaaaa', beta: 'bbbbbbbbbbbbbbbb', gamma: 'ccccccccccccccc', delta: 'ddddd' });
console.log(Array.from({ length: 30 }, (_, i) => i * 3));
console.log(Array.from({ length: 120 }, (_, i) => i));
console.log(['apple', 'banana', 'cherry', 'date', 'elderberry', 'fig', 'grape', 'honeydew', 'kiwi', 'lemon']);
console.log({ list: [{ id: 1, name: 'one', tags: ['a', 'b'] }, { id: 2, name: 'two', tags: [] }], ok: true, count: 2 });
console.log([1, , 3, , , 6], new Array(5), Object.assign([1, 2], { extra: 'x' }));

// Strings: quotes, escapes, C1 controls, lone surrogates, long strings.
console.log(["it's", 'say "hi"', `both ' and "`, 'all \'"`', 'tab\there', '\x01\x7f', '\x85\x9f', '\ud800', 'a\udc00b', '😀']);
console.log(inspect('x'.repeat(20)), inspect('line1\nline2\nline3 and more'));
console.log({ long: 'word '.repeat(20) });
console.log([inspect('a\nb'), 'multi\nline']);

// Keys that need quotes, and symbol keys.
console.log({ 'a-b': 1, '1x': 2, 'valid_key': 3, '': 4, [Symbol.for('reg')]: 5 });

// util.inspect.custom and options.
const custom = { [inspect.custom](depth, options, insp) { return `Custom<${depth},${typeof options.stylize},${insp === inspect}>`; } };
console.log(custom, [custom], inspect(custom));
console.log({ inner: { [inspect.custom]() { return { replaced: true }; } } });
console.log(inspect({ a: 1, b: [1, 2] }, { compact: false }));
console.log(inspect({ a: 1, b: 'two' }, { breakLength: 3 }));
console.log(inspect(new Map([[1, { a: [1, 2] }]]), { depth: 0 }), inspect([1, 2, 3], { maxArrayLength: 2 }));
console.log(inspect('abcdef', { maxStringLength: 3 }), inspect({ b: 1, a: 2 }, { sorted: true }));
console.log(inspect(123456789.123, { numericSeparator: true }), inspect(-0), inspect([0, -0]));
console.log(inspect(Object.create(Foo.prototype)), inspect(Object.create({})), inspect(Object.create(Object.create(null))));
console.log(Object.assign(Object.create({ inherited: 1 }), { own: 2 }));
const tagged = { [Symbol.toStringTag]: 'Tagged', v: 1 };
console.log(tagged);
console.log(Promise.resolve(4), Promise.reject(new Error('x')).catch(() => {}) && Promise.resolve([1]), new Promise(() => {}));
console.log(new WeakMap(), new WeakSet(), [globalThis === global]);
console.log((function () { return arguments; })(1, 'two'));

// util.format.
console.log(format('%s %d %j %o', 'str', 42, { j: [1] }, { o: [1, { deep: 2 }] }));
console.log(format('%s|%s|%s|%s', 1.5, -0, 10n, Symbol('q')), format('%s', { a: { b: { c: 1 } } }), format('%s', [1, [2]]));
console.log(format('%i %f %d', '42.9px', '1.5e3', '0x10'), format('%d %i', 10n, 7n), format('%O', { a: { b: { c: { d: 1 } } } }));
console.log(format('100%% sure %c done', 'color: red'), format('%s', 'only'), format('extra', 1, 'two', { three: 3 }), format(1, 2), format('%z %s'));
console.log(format('%j', (() => { const c = {}; c.c = c; return c; })()), format('%s', null, undefined), format());
console.log(format('%s', new Error('in format').message), format('%s', class Q {}), format('%s', function f() {}));
console.log(util.formatWithOptions({ compact: false }, '%o', [1]), util.stripVTControlCharacters('\u001b[31mred\u001b[39m'));

// Objects with their own inspect output, hidden properties, and an emitter.
console.log(new URL('https://a.b/c?d#e'), new URLSearchParams('a=1&b=2'));
console.log(util.inspect(Object.defineProperty({}, 'hidden', { value: 1 }), { showHidden: true }));
console.log(new (require('events'))());
console.log(new (class extends Map {})([[1, 2]]), new (class Q extends Array {})(1, 2), Object.setPrototypeOf(function f() {}, null));
