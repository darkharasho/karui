'use strict';
// Checks the IPC wire (`js/shared/wire.js`): with the native structured clone (v2) every corpus
// value must come back exactly as the JS codec (v1) returns it, and the refused values must throw
// the same error. Run on karui-js with the natives in `globalThis.__cloneNative` (see
// codec_suite.rs). `check-wire.js globals` checks that wire.js keeps working after the page
// replaces the globals it uses.
const fs = require('fs');
const path = require('path');
const { isDeepStrictEqual } = require('util');

const here = __dirname;
const load = (file, requires) => {
  const module_ = { exports: {} };
  new Function('module', 'exports', 'require', fs.readFileSync(path.join(here, '../../js/shared', file), 'utf8'))(
    module_,
    module_.exports,
    (id) => requires[id],
  );
  return module_.exports;
};
const codec = load('codec.js', {});
const { createWire } = load('wire.js', { 'shared/codec': codec });
const { corpus, refused } = require('./corpus.js');

const native = createWire(globalThis.__cloneNative);
const js = createWire(null);

let failures = 0;
const fail = (name, why) => {
  failures++;
  console.log(`FAIL ${name}: ${why}`);
};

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

if (process.argv[2] === 'globals') {
  const value = { a: [1, new Map([[1, 2]])] };
  const boom = () => {
    throw new Error('a replaced global was used');
  };
  globalThis.JSON = { parse: boom, stringify: boom };
  Object.keys = boom;
  Map.prototype.set = boom;
  const back = native.decode(native.encode({ k: 'event', channel: 'c', args: [value] }));
  if (back.args[0].a[0] !== 1 || !(back.args[0].a[1] instanceof Map)) fail('globals', 'round trip differs');
} else {
  for (const [name, make] of Object.entries(corpus)) {
    let expected;
    let actual;
    try {
      const message = (x) => ({ k: 'event', channel: 'c', args: [x] });
      const original = make();
      expected = js.decode(js.encode(message(original)));
      const text = native.encode(message(original));
      const envelope = JSON.parse(text);
      if (envelope.v !== 2 || envelope.channel !== 'c') throw new Error(`bad envelope ${text.slice(0, 60)}`);
      actual = native.decode(text);
    } catch (err) {
      fail(name, `threw ${err && err.stack ? err.stack : err}`);
      continue;
    }
    if (!isDeepStrictEqual({ v: actual }, { v: expected })) {
      fail(name, 'native differs from the JS codec');
      continue;
    }
    if (identityShape(actual) !== identityShape(expected)) fail(name, 'sharing or cycles differ');
    const a = actual.args[0];
    const e = expected.args[0];
    if (a !== null && a !== undefined && Object.getPrototypeOf(a) !== Object.getPrototypeOf(e)) fail(name, 'prototype differs');
    if (a instanceof Error && (a.stack !== e.stack || a.name !== e.name)) fail(name, 'error stack or name differs');
  }
  for (const [name, make] of Object.entries(refused)) {
    for (const [label, wire] of [['native', native], ['js', js]]) {
      try {
        wire.encode({ k: 'event', channel: 'c', args: [make()] });
        fail(name, `${label} encode accepted it`);
      } catch (err) {
        if (!(err instanceof Error) || err.message !== 'An object could not be cloned.') fail(name, `${label} wrong error: ${err && err.message}`);
      }
    }
  }
  // A Proxy is refused by the native clone, as in Electron (the JS codec cannot tell one apart).
  try {
    native.encode({ k: 'event', channel: 'c', args: [new Proxy({}, {})] });
    fail('proxy', 'native encode accepted a Proxy');
  } catch (err) {
    if (!(err instanceof Error) || err.message !== 'An object could not be cloned.') fail('proxy', `wrong error: ${err && err.message}`);
  }
  // A non-string channel is null in the envelope; the JS wire reads v2 only with a native.
  if (JSON.parse(native.encode({ k: 'send', channel: 5, args: [] })).channel !== null) fail('channel', 'a non-string channel is not null');
  try {
    js.decode('{"v":2,"channel":null,"sc":"AA=="}');
    fail('no native', 'decoded v2 without a native');
  } catch (err) {
    if (err.message !== 'karui: v2 IPC message without the native codec') fail('no native', `wrong message ${err.message}`);
  }
  const v1 = codec.encode({ k: 'send', channel: 'x', args: [1] });
  if (native.decode(v1).args[0] !== 1) fail('v1', 'native wire cannot read v1');
}

console.log(failures === 0 ? 'ok' : `${failures} failure(s)`);
process.exit(failures === 0 ? 0 : 1);
