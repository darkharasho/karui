// CommonJS: relative require, JSON, index.js, __filename/__dirname, cycles, require.cache.
const a = require('./fixtures/cjs/a');
console.log(a.name, a.self);
console.log(require('./fixtures/cjs/data.json'));
console.log(require('./fixtures/cjs/dir').kind);
console.log(require('./fixtures/cjs/replace')());
console.log(require('./fixtures/cjs/uses-pkg'));

console.log(__filename.endsWith('cjs-basic.js'), __dirname.length === __filename.length - 'cjs-basic.js'.length - 1);
console.log(this === module.exports, require.main === module, module.id, module.filename === __filename);

const cycle = require('./fixtures/cjs/cycle-a');
console.log(cycle);

const resolved = require.resolve('./fixtures/cjs/a');
console.log(resolved.endsWith('a.js'), require.cache[resolved].exports === a);
console.log(require('./fixtures/cjs/a') === a, require('./fixtures/cjs/a.js') === a);
delete require.cache[resolved];
console.log(require('./fixtures/cjs/a') === a);
console.log(typeof require.resolve.paths, require.resolve('node:module'), require.resolve('module'));
try {
  require('module').createRequire('relative/path.js');
} catch (err) {
  console.log(err.code);
}
