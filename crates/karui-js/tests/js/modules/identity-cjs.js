// The same module through require() and import() gives the same objects.
const cjs = require('./fixtures/cjs/lib.cjs');
const esm = require('./fixtures/esm/no-default.mjs');
Promise.all([import('./fixtures/cjs/lib.cjs'), import('./fixtures/esm/no-default.mjs')]).then(([c, e]) => {
  console.log(c.default === cjs, e === esm);
});
