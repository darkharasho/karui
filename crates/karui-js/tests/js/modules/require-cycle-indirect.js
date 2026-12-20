// A require(esm) cycle through one more module: a.mjs imports b.cjs, which require()s c.mjs,
// which imports a.mjs.
require('./fixtures/cycle3/a.mjs');
console.log('main done');
