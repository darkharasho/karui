'use strict';

// Node 24's module loader: CommonJS `require`, ES modules, and the built-ins under js/node/.
// Resolution is in internal/modules/resolve.js, CommonJS in internal/modules/cjs.js and ES modules
// in internal/modules/esm.js; this file holds the built-ins and the entry points.
//
// Exports:
//   resolve(specifier, parentPath, mode)  - { kind: 'builtin' | 'cjs' | 'esm' | 'json', path };
//                                           mode is 'require' or 'import'
//   requireBuiltin(name)                  - the exports of js/node/<file>
//   registerBuiltin(name, file)           - adds a built-in (file is relative to js/)
//   registerInternalPrefix('ext/')        - lets built-ins require the internal modules under ext/
//   builtinName(specifier), isBuiltin(name), builtinModules()
//   Module                                - the CommonJS module class (`require('module')`)
//   init(options)                         - { sources, internalRequire, internalCached, cwd,
//                                           windows }
//   runMain(filename), runEval(source)    - the entry points
//   unsettledMain()                       - the main ES module's URL if its evaluation has not
//                                           finished (top-level await), else null
//   importModule, importMeta              - the engine's module hooks (src/engine/modules.rs)
//
// A built-in is CommonJS, `(exports, require, module, internal)` with `internal` being
// `{ ops, errors, primordials }`, and is listed in BUILTINS. Its `require` reaches other built-ins,
// `internal/*` modules and the vendored packages `vendor/*` (js/vendor/, made by js-vendor/),
// which get the same `require`.

const { ops, primordials } = internal;
const { ObjectKeys, ObjectPrototypeHasOwnProperty } = primordials;

// Set before the modules below load, as they require this one back.
Object.assign(module.exports, {
  init,
  resolve: (specifier, parentPath, mode) => resolution.resolve(specifier, parentPath, mode),
  requireBuiltin,
  registerBuiltin,
  registerInternalPrefix,
  builtinName,
  isBuiltin,
  builtinModules,
  runMain,
  runEval,
  unsettledMain: () => esm.unsettledMain(),
  importModule: (specifier, referrer, dynamic) => esm.importModule(specifier, referrer, dynamic),
  importMeta: (record, meta) => esm.importMeta(record, meta),
});

const resolution = require('internal/modules/resolve');
const cjs = require('internal/modules/cjs');
const esm = require('internal/modules/esm');

module.exports.Module = cjs.Module;

const { codedError } = resolution;

// name -> file under js/. Every name is found with or without `node:`, except PREFIX_ONLY ones.
const BUILTINS = {
  assert: 'node/assert.js',
  'assert/strict': 'node/assert_strict.js',
  buffer: 'node/buffer.js',
  child_process: 'node/child_process.js',
  constants: 'node/constants.js',
  crypto: 'node/crypto.js',
  events: 'node/events.js',
  fs: 'node/fs.js',
  'fs/promises': 'node/fs_promises.js',
  http: 'node/http.js',
  module: 'node/module.js',
  net: 'node/net.js',
  os: 'node/os.js',
  path: 'node/path.js',
  querystring: 'node/querystring.js',
  'path/posix': 'node/path_posix.js',
  'path/win32': 'node/path_win32.js',
  process: 'node/process.js',
  stream: 'node/stream.js',
  'stream/promises': 'node/stream_promises.js',
  string_decoder: 'node/string_decoder.js',
  tty: 'node/tty.js',
  url: 'node/url.js',
  util: 'node/util.js',
  'util/types': 'node/util_types.js',
  zlib: 'node/zlib.js',
};
// Built-ins that need the `node:` prefix, as in Node.
const PREFIX_ONLY = new Set(['sea', 'sqlite', 'test', 'test/reporters']);

let sources;
let internalRequire;
let internalCached;

// Called once by the bootstrap, before anything loads.
function init(options) {
  sources = options.sources;
  internalRequire = options.internalRequire;
  internalCached = options.internalCached;
  resolution.configure(options);
}

// The built-in a specifier names, or null.
function builtinName(specifier) {
  if (specifier.startsWith('node:')) {
    const name = specifier.slice(5);
    return ObjectPrototypeHasOwnProperty(BUILTINS, name) ? name : null;
  }
  return ObjectPrototypeHasOwnProperty(BUILTINS, specifier) && !PREFIX_ONLY.has(specifier) ? specifier : null;
}

const builtinCache = new Map();

function registerBuiltin(name, file) {
  BUILTINS[name] = file;
}

// Extension sources (`electron/app.js`) are internal modules, like `internal/*`, which a built-in
// reaches by `require('electron/app')`; the prefix is the first path segment.
const internalPrefixes = new Set(['internal/']);

function registerInternalPrefix(prefix) {
  internalPrefixes.add(prefix);
}

function builtinRequire(id) {
  if (internalPrefixes.has(id.slice(0, id.indexOf('/') + 1))) return internalRequire(id);
  if (id.startsWith('vendor/')) return loadBuiltinFile(id, `${id}.js`);
  const name = builtinName(id);
  if (name === null) throw codedError(Error, 'ERR_UNKNOWN_BUILTIN_MODULE', `No such built-in module: ${id}`);
  return requireBuiltin(name);
}

function requireBuiltin(name) {
  return loadBuiltinFile(name, BUILTINS[name]);
}

// Runs (once) the built-in or vendored module in `file` (under js/), cached by `id`.
function loadBuiltinFile(id, file) {
  const cached = builtinCache.get(id);
  if (cached) return cached.exports;
  // A built-in the bootstrap already loaded as an internal module (node/events, for `process`)
  // is that same instance.
  const early = file === undefined ? undefined : internalCached(file.slice(0, -3));
  if (early) {
    builtinCache.set(id, early);
    return early.exports;
  }
  const source = file === undefined ? undefined : sources[file];
  if (typeof source !== 'string') throw codedError(Error, 'ERR_UNKNOWN_BUILTIN_MODULE', `No such built-in module: ${id}`);
  const module = { id, exports: {}, loaded: false };
  builtinCache.set(id, module);
  try {
    const fn = ops.compileFunction(source, `node:${id}`, ['exports', 'require', 'module', 'internal']);
    fn.call(module.exports, module.exports, builtinRequire, module, internal);
  } catch (err) {
    builtinCache.delete(id);
    throw err;
  }
  module.loaded = true;
  return module.exports;
}

function builtinModules() {
  return ObjectKeys(BUILTINS)
    .filter((name) => !name.startsWith('_') && !PREFIX_ONLY.has(name))
    .sort();
}

function isBuiltin(name) {
  return typeof name === 'string' && builtinName(name) !== null;
}

// Runs the main script: `.mjs`, or `.js` under `"type": "module"`, as ESM; anything else as
// CommonJS. Throws what it throws; an ESM main's rejected evaluation is an unhandled rejection.
function runMain(filename) {
  let resolved;
  try {
    resolved = resolution.resolve(filename, null, 'require');
  } catch (err) {
    if (err.code === 'MODULE_NOT_FOUND') err.requireStack = [];
    throw err;
  }
  const { kind, path } = resolved;
  if (kind === 'esm') esm.runMain(path);
  else cjs.runMain(path, kind);
}

// `-e <code>`: CommonJS-style, with require() relative to the working directory.
function runEval(source) {
  cjs.runEval(source);
}
