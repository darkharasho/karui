// Checks the IPC codec against structuredClone: for every corpus value, decode(encode(x)) must be
// deep-equal to structuredClone(x), and the refused values must throw in both.
//   node check-node.mjs            (or karui-node check-node.mjs)
import { readFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { isDeepStrictEqual } from 'node:util';

const here = path.dirname(fileURLToPath(import.meta.url));
const require = createRequire(import.meta.url);
const module_ = { exports: {} };
new Function('module', 'exports', readFileSync(path.join(here, '../../js/shared/codec.js'), 'utf8'))(module_, module_.exports);
const { encode, decode } = module_.exports;
const { corpus, refused } = require('./corpus.js');

let failures = 0;
const fail = (name, why) => {
  failures++;
  console.log(`FAIL ${name}: ${why}`);
};

// Same-shaped values have the same sharing and cycles: compare the identity pattern too.
function identityShape(value) {
  const seen = new Map();
  const walk = (v, out) => {
    if (v === null || (typeof v !== 'object' && typeof v !== 'function')) return;
    if (seen.has(v)) {
      out.push(seen.get(v));
      return;
    }
    seen.set(v, seen.size);
    out.push('new');
    if (v instanceof Map) for (const [k, x] of v) (walk(k, out), walk(x, out));
    else if (v instanceof Set) for (const x of v) walk(x, out);
    else if (ArrayBuffer.isView(v)) walk(v.buffer, out);
    else if (!(v instanceof ArrayBuffer) && !(v instanceof Date) && !(v instanceof RegExp)) {
      for (const key of Object.keys(v)) walk(v[key], out);
    }
  };
  const out = [];
  walk(value, out);
  return out.join(',');
}

for (const [name, make] of Object.entries(corpus)) {
  let expected;
  try {
    expected = structuredClone(make());
  } catch (err) {
    fail(name, `structuredClone refuses it: ${err.message}`);
    continue;
  }
  let actual;
  try {
    const text = encode(make());
    if (typeof text !== 'string') throw new Error('encode did not return a string');
    actual = decode(text);
  } catch (err) {
    fail(name, `codec threw ${err && err.stack ? err.stack : err}`);
    continue;
  }
  const wrap = (v) => ({ v });
  // structuredClone turns a Node Buffer into a Uint8Array too, so the two are comparable.
  if (!isDeepStrictEqual(wrap(actual), wrap(expected))) {
    fail(name, `differs from structuredClone\n  codec: ${String(Object.prototype.toString.call(actual))}\n`);
    continue;
  }
  if (identityShape(actual) !== identityShape(expected)) fail(name, 'sharing or cycles differ from structuredClone');
  if (actual !== null && actual !== undefined && Object.getPrototypeOf(actual) !== Object.getPrototypeOf(expected)) fail(name, 'prototype differs');
}

for (const [name, make] of Object.entries(refused)) {
  let cloneThrew = false;
  try {
    structuredClone(make());
  } catch {
    cloneThrew = true;
  }
  if (!cloneThrew) {
    fail(name, 'structuredClone accepts it (corpus is wrong)');
    continue;
  }
  try {
    encode(make());
    fail(name, 'encode accepted it');
  } catch (err) {
    if (err.message !== 'An object could not be cloned.') fail(name, `wrong message: ${err.message}`);
  }
}

// Malformed input is an error, never a crash or a polluted prototype.
for (const text of ['', 'null', '{"v":2,"root":1,"refs":[]}', '{"v":1,"root":["r",5],"refs":[]}', '{"v":1,"root":["zz"],"refs":[]}']) {
  try {
    decode(text);
    fail('malformed', `decode accepted ${JSON.stringify(text)}`);
  } catch {
    // expected
  }
}
if ({}.polluted !== undefined) fail('prototype pollution', '__proto__ key polluted Object.prototype');

console.log(failures === 0 ? `ok ${Object.keys(corpus).length} values, ${Object.keys(refused).length} refused` : `${failures} failure(s)`);
process.exit(failures === 0 ? 0 : 1);
