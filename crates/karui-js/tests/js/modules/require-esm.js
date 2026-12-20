// require() of ES modules: works for a synchronous graph, throws for top-level await.
const ns = require('./fixtures/esm/sync.mjs');
console.log(Object.keys(ns), ns.__esModule, ns.default, ns.x);
console.log(Object.prototype.toString.call(ns));
const plain = require('./fixtures/esm/no-default.mjs');
console.log(Object.keys(plain), plain.__esModule);
console.log(require('./fixtures/esm/sync.mjs') === ns);
for (const file of ['./fixtures/esm/tla.mjs', './fixtures/esm/imports-tla.mjs']) {
  try {
    require(file);
    console.log('no error');
  } catch (err) {
    console.log(err.code, err.message.split('\n')[0]);
  }
}
// A synchronous throw is thrown by require(), and is not also an unhandled rejection.
try {
  require('./fixtures/esm/throws.mjs');
} catch (err) {
  console.log(err.message);
}
