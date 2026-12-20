// The new built-ins as ES modules: default and named exports.
import path, { join, posix, win32 } from 'node:path';
import { EventEmitter, once, EventEmitterAsyncResource } from 'events';
import util, { inspect, promisify } from 'util';
import { isDate } from 'util/types';
import assert, { strictEqual } from 'assert';
import strict from 'assert/strict';
import url, { fileURLToPath, pathToFileURL } from 'url';
import querystring from 'querystring';

console.log(join('a', 'b').split(path.sep).join('/'), join === path.join, path.posix === posix, typeof win32.join, typeof EventEmitter, typeof once, typeof EventEmitterAsyncResource);
console.log(inspect({ a: [1] }), typeof promisify, util.types.isDate === isDate, isDate(new Date()));
console.log(typeof assert, typeof strictEqual, strict === assert.strict);
console.log(fileURLToPath(import.meta.url).endsWith('esm-imports.mjs'), pathToFileURL('/x y').href.startsWith('file:///'), typeof url.parse);
console.log(querystring.stringify({ a: [1, 2], b: 'c d' }), querystring.parse('x=1&x=2&y'));
