// ESM importing CommonJS: default is module.exports, plus named exports.
import cjs, { named, other } from './fixtures/cjs/lib.cjs';
import * as ns from './fixtures/cjs/lib.cjs';
import old from './fixtures/typemod/old.cjs';
import data from './fixtures/cjs/data.json' with { type: 'json' };

console.log(cjs, named, other);
console.log(Object.keys(ns), ns.default === cjs, ns['module.exports'] === cjs);
console.log(old.how, data.answer);
const again = await import('./fixtures/cjs/lib.cjs');
console.log(again === ns);
