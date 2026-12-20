const util = require('util');

function add(a, b, cb) {
  setTimeout(() => (a < 0 ? cb(new Error('negative')) : cb(null, a + b)), 1);
}
function custom() {}
custom[util.promisify.custom] = () => Promise.resolve('from custom');

console.log(typeof util.promisify.custom, util.promisify.custom === Symbol.for('nodejs.util.promisify.custom'));
console.log(util.promisify(custom) === custom[util.promisify.custom]);
const p = util.promisify(add);
console.log(util.promisify(p) === p);

(async () => {
  console.log(await p(1, 2));
  try {
    await p(-1, 2);
  } catch (err) {
    console.log('rejected:', err.message);
  }
  console.log(await util.promisify(custom)());

  const cb = util.callbackify(async (x) => {
    if (x) throw null;
    return 'ok';
  });
  await new Promise((resolve) => cb(false, (err, v) => { console.log('callbackify:', err, v); resolve(); }));
  await new Promise((resolve) => cb(true, (err) => { console.log('callbackify:', err.code, err.reason); resolve(); }));

  try {
    util.promisify(1);
  } catch (err) {
    console.log(err.code);
  }

  function Animal() {}
  Animal.prototype.speak = () => 'sound';
  function Dog() {}
  util.inherits(Dog, Animal);
  console.log(new Dog().speak(), Dog.super_ === Animal, Object.getPrototypeOf(Dog.prototype) === Animal.prototype);

  const dep = util.deprecate(() => 'still works', 'old() is deprecated', 'DEP_TEST');
  console.log(dep(), dep());

  console.log(util.isDeepStrictEqual({ a: [1, { b: 2 }] }, { a: [1, { b: 2 }] }), util.isDeepStrictEqual([0], [-0]), util.isDeepStrictEqual(NaN, NaN));
  console.log(util.types.isPromise(Promise.resolve()), util.types.isPromise({ then() {} }), util.types.isDate(new Date()), util.types.isRegExp(/x/));
  console.log(util.types.isUint8Array(Buffer.alloc(1)), util.types.isAnyArrayBuffer(new ArrayBuffer(1)), util.types.isNativeError(new TypeError()), util.types.isNativeError({ name: 'Error' }));
  console.log(require('util/types') === util.types, util.TextEncoder === TextEncoder, util.TextDecoder === TextDecoder);
})();
