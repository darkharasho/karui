// The same module through require() and import gives the same objects.
import { createRequire } from 'node:module';
import cjs from './fixtures/cjs/lib.cjs';
import * as esm from './fixtures/esm/no-default.mjs';

const require = createRequire(import.meta.url);
console.log(require('./fixtures/cjs/lib.cjs') === cjs);
console.log(require('./fixtures/esm/no-default.mjs') === esm);
console.log((await import('./fixtures/esm/no-default.mjs')) === esm);
console.log((await import('./fixtures/cjs/lib.cjs')).default === cjs);
