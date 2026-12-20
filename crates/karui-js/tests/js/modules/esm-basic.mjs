// ESM: static imports, import.meta, dynamic import(), top-level await, a built-in.
import { value } from './fixtures/esm/lib.mjs';
import def from './fixtures/esm/lib.mjs';
import moduleDefault, { createRequire, isBuiltin, builtinModules } from 'node:module';
import { how } from './fixtures/typemod/esm.js';
import fs, { readFileSync } from 'node:fs';

console.log(value, def, how);
console.log(import.meta.url.startsWith('file:///'), import.meta.url.endsWith('/esm-basic.mjs'));
console.log(import.meta.filename.endsWith('esm-basic.mjs'), typeof import.meta.dirname);
console.log(import.meta.resolve('./fixtures/esm/lib.mjs').endsWith('/fixtures/esm/lib.mjs'));
console.log(typeof require, typeof module, typeof exports);

const dyn = await import('./fixtures/esm/dyn.mjs');
console.log(dyn.default);
await new Promise((resolve) => setTimeout(resolve, 5));
console.log('after top-level await');

console.log(typeof createRequire, moduleDefault.createRequire === createRequire);
console.log(isBuiltin('node:module'), isBuiltin('module'), isBuiltin('nope'), builtinModules.includes('module'));
console.log(typeof fs.readFileSync, readFileSync === fs.readFileSync, readFileSync(new URL(import.meta.url), 'utf8').startsWith('// ESM'));
const req = createRequire(import.meta.url);
console.log(req("./fixtures/cjs/data.json").answer);
