const assert = require('assert');
const strict = require('assert/strict');

function show(label, fn) {
  try {
    fn();
    console.log(label, 'passed');
  } catch (err) {
    console.log(label, err.name, err.code, err instanceof assert.AssertionError, err.operator, err.generatedMessage);
  }
}

console.log(typeof assert, assert.strict === strict, strict.strict === strict, strict.equal === strict.strictEqual);

show('ok', () => assert.ok(1));
show('ok falsy', () => assert(0));
show('equal loose', () => assert.equal(1, '1'));
show('equal', () => assert.equal(1, 2));
show('strictEqual', () => assert.strictEqual(1, '1'));
show('strictEqual msg', () => assert.strictEqual(1, 2, 'custom message'));
show('notStrictEqual', () => assert.notStrictEqual(1, 1));
show('deepEqual loose', () => assert.deepEqual({ a: 1 }, { a: '1' }));
show('deepStrictEqual loose', () => assert.deepStrictEqual({ a: 1 }, { a: '1' }));
show('maps', () => assert.deepStrictEqual(new Map([[1, { a: [1] }], [{ k: 1 }, 'v']]), new Map([[{ k: 1 }, 'v'], [1, { a: [1] }]])));
show('maps differ', () => assert.deepStrictEqual(new Map([[1, 2]]), new Map([[1, 3]])));
show('sets', () => assert.deepStrictEqual(new Set([{ a: 1 }, 2]), new Set([2, { a: 1 }])));
show('buffers', () => assert.deepStrictEqual(Buffer.from('abc'), Buffer.from('abc')));
show('buffers differ', () => assert.deepStrictEqual(Buffer.from('abc'), Buffer.from('abd')));
show('buffer vs uint8', () => assert.deepStrictEqual(Buffer.from('a'), new Uint8Array([97])));
show('buffer vs uint8 loose', () => assert.deepEqual(Buffer.from('a'), new Uint8Array([97])));
show('-0', () => assert.deepStrictEqual(0, -0));
show('-0 loose', () => assert.deepEqual(0, -0));
show('NaN', () => assert.deepStrictEqual([NaN], [NaN]));
show('dates', () => assert.deepStrictEqual(new Date(1), new Date(2)));
show('regexps', () => assert.deepStrictEqual(/a/g, /a/g));
show('regexp lastIndex', () => {
  const r = /a/g;
  r.lastIndex = 3;
  assert.deepStrictEqual(r, /a/g);
});
show('prototype', () => assert.deepStrictEqual(Object.create(null), {}));
show('prototype loose', () => assert.deepEqual(Object.create(null), {}));
show('boxed', () => assert.deepStrictEqual(new Number(1), new Number(2)));
show('errors', () => assert.deepStrictEqual(new Error('a'), new Error('b')));
show('symbols', () => assert.deepStrictEqual({ [Symbol.for('s')]: 1 }, { [Symbol.for('s')]: 2 }));
show('notDeepStrictEqual', () => assert.notDeepStrictEqual({ a: 1 }, { a: 1 }));
show('throws regex', () => assert.throws(() => { throw new Error('Wrong value'); }, /^Error: Wrong value$/));
show('throws regex mismatch', () => assert.throws(() => { throw new Error('x'); }, /nope/));
show('throws object', () => assert.throws(() => { const e = new TypeError('bad'); e.code = 'E1'; throw e; }, { name: 'TypeError', message: 'bad', code: 'E1' }));
show('throws object mismatch', () => assert.throws(() => { throw new TypeError('bad'); }, { message: 'other' }));
show('throws class', () => assert.throws(() => { throw new TypeError('bad'); }, TypeError));
show('throws validator', () => assert.throws(() => { throw new Error('v'); }, (err) => err.message === 'v'));
show('throws none', () => assert.throws(() => {}));
show('doesNotThrow', () => assert.doesNotThrow(() => { throw new Error('oops'); }));
show('match', () => assert.match('abc', /b/));
show('match fails', () => assert.match('abc', /z/));
show('fail', () => assert.fail('boom'));
show('ifError', () => assert.ifError(null));
show('strict.deepEqual', () => strict.deepEqual({ a: 1 }, { a: '1' }));

const err = new assert.AssertionError({ actual: 1, expected: 2, operator: 'strictEqual' });
console.log(err.name, err.code, err.actual, err.expected, err.operator, err.generatedMessage);
try {
  assert.strictEqual('a', 'b');
} catch (e) {
  console.log(e.actual, e.expected);
}

(async () => {
  await assert.rejects(Promise.reject(new Error('no')), /no/);
  console.log('rejects passed');
  await assert.rejects(async () => { throw new TypeError('t'); }, TypeError);
  console.log('rejects fn passed');
  try {
    await assert.rejects(Promise.resolve(1));
  } catch (e) {
    console.log('rejects', e.code, e.operator);
  }
  try {
    await assert.rejects(() => 'not a promise');
  } catch (e) {
    console.log('rejects', e.code);
  }
  await assert.doesNotReject(Promise.resolve(1));
  console.log('doesNotReject passed');
})();
