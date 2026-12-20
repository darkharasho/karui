// import() resolves relative to the module that calls it, not the main one.
require('./fixtures/nested/deep/load.cjs')()
  .then((ns) => {
    console.log(ns.where);
    return import('./fixtures/nested/deep/load.mjs');
  })
  .then((ns) => ns.load())
  .then((ns) => console.log(ns.where));
