'use strict';

// ES modules on the engine's module primitives (src/engine/modules.rs): compiling and linking,
// the engine's hooks (`importModule`, `importMeta`), facades for CommonJS, JSON and built-ins,
// and require() of ES modules.
//
// A facade is a small generated module whose default export is `module.exports` and whose named
// exports are the own enumerable identifier keys of the exports when it is first imported, plus
// 'module.exports' as in Node.

const { ops, primordials } = internal;
const { ObjectKeys, ObjectPrototypeHasOwnProperty, JSONStringify, InternalError } = primordials;
const loader = require('internal/loader');
const cjs = require('internal/modules/cjs');
const { codedError, dirname, pathToFileURL, referrerPath, readFile, stripBOM, resolve } = require(
  'internal/modules/resolve',
);

// Module record -> { url, path, exports? (for facades) }
const recordInfo = new WeakMap();
// File path -> ES module record, and path or 'node:<name>' -> facade record.
const esmRecords = new Map();
const facades = new Map();
// File path -> what require() of that ES module returns.
const requiredESM = new Map();

// The paths of ES modules whose graph is being loaded or linked. require() of one is a cycle.
const inProgress = new Set();
// The graph loads on the stack, innermost last: `compiled` holds the paths each compiled, which it
// clears when it ends; `byRequire` is true for a load require() started.
const loads = [];

// Runs `fn`, a graph load; the modules it compiles are in progress until it returns.
function withLoad(byRequire, fn) {
  const load = { compiled: [], byRequire };
  loads.push(load);
  try {
    return fn();
  } finally {
    loads.pop();
    for (const path of load.compiled) inProgress.delete(path);
  }
}

function compileESM(path) {
  let record = esmRecords.get(path);
  if (record) return record;
  const url = pathToFileURL(path);
  record = ops.compileModule(stripBOM(readFile(path)), url);
  recordInfo.set(record, { url, path });
  esmRecords.set(path, record);
  inProgress.add(path);
  if (loads.length) loads[loads.length - 1].compiled.push(path);
  return record;
}

// A root module (the main one, or one require()d): compiled, loaded and linked.
function linkESM(path, byRequire) {
  return withLoad(byRequire, () => {
    const record = compileESM(path);
    ops.moduleLink(record);
    return record;
  });
}

const IDENTIFIER = /^[A-Za-z_$][A-Za-z0-9_$]*$/;

// A module whose default export is `exports`, with a named export for each own enumerable key
// that is an identifier (as read now), plus 'module.exports'.
function facade(key, url, exports, named) {
  let record = facades.get(key);
  if (record) return record;
  // A CommonJS module still loading (in a cycle) gets a facade of its exports so far, which is
  // not kept: the next import sees the finished exports.
  const loading = cjs.Module._cache[key];
  const keep = !(loading && !loading.loaded);
  const names =
    named && exports !== null && (typeof exports === 'object' || typeof exports === 'function')
      ? ObjectKeys(exports).filter((name) => IDENTIFIER.test(name) && name !== 'default')
      : [];
  let source = 'const exports = import.meta.exports;\nexport default exports;\n';
  source += "export { exports as 'module.exports' };\n";
  names.forEach((name, i) => {
    source += `const e${i} = exports[${JSONStringify(name)}];\nexport { e${i} as ${JSONStringify(name)} };\n`;
  });
  record = ops.compileModule(source, url);
  recordInfo.set(record, { url, path: null, exports });
  if (keep) facades.set(key, record);
  return record;
}

// The engine's load hook: the module record for `import specifier` in the script `referrer`.
// For import() (`dynamic`), the record's graph is loaded here too.
function importModule(specifier, referrer, dynamic) {
  if (!dynamic) return importRecord(specifier, referrer);
  return withLoad(false, () => {
    const record = importRecord(specifier, referrer);
    ops.moduleLoad(record);
    return record;
  });
}

// A static import, in a graph require() is loading, of a module an outer load is still loading
// (a require(esm) cycle through an import): Node refuses it. Loads import() starts are exempt.
function checkImportCycle(specifier, parentPath, path) {
  const load = loads[loads.length - 1];
  if (load && load.byRequire && inProgress.has(path) && !load.compiled.includes(path)) {
    throw codedError(
      Error,
      'ERR_REQUIRE_CYCLE_MODULE',
      `Cannot import Module ${specifier} in a cycle. (from ${parentPath || 'unknown'})`,
    );
  }
}

function importRecord(specifier, referrer) {
  const parentPath = referrerPath(referrer);
  const { kind, path } = resolve(specifier, parentPath, 'import');
  switch (kind) {
    case 'builtin':
      return facade(`node:${path}`, `node:${path}`, loader.requireBuiltin(path), true);
    case 'esm':
      checkImportCycle(specifier, parentPath, path);
      return compileESM(path);
    case 'json': {
      let record = esmRecords.get(path);
      if (!record) {
        const url = pathToFileURL(path);
        record = ops.compileJsonModule(stripBOM(readFile(path)), url);
        recordInfo.set(record, { url, path });
        esmRecords.set(path, record);
      }
      return record;
    }
    default: {
      const cached = cjs.Module._cache[path];
      const exports = cached ? cached.exports : cjs.loadCJS(path, kind, null).exports;
      return facade(path, pathToFileURL(path), exports, true);
    }
  }
}

// The engine's import.meta hook.
function importMeta(record, meta) {
  const info = recordInfo.get(record);
  if (!info) return;
  if (info.path === null) {
    meta.exports = info.exports;
    return;
  }
  meta.dirname = dirname(info.path);
  meta.filename = info.path;
  meta.resolve = (specifier) => {
    const { kind, path } = resolve(String(specifier), info.path, 'import');
    return kind === 'builtin' ? `node:${path}` : pathToFileURL(path);
  };
  meta.url = info.url;
}

function requireCycleError(path, parent) {
  const from = parent && parent.filename ? parent.filename : 'unknown';
  return codedError(
    Error,
    'ERR_REQUIRE_CYCLE_MODULE',
    `Cannot require() ES Module ${path} in a cycle. (from ${from}) A cycle involving require(esm) is not ` +
      'allowed to maintain invariants mandated by the ECMAScript specification. Try making at least part of ' +
      'the dependency in the graph lazily loaded.',
  );
}

// What SpiderMonkey throws when asked to link or evaluate a module that is evaluating (its own
// code, or code it runs, require()s it). SpiderMonkey has no public way to ask a module's status.
function isEvaluatingError(err) {
  return err instanceof InternalError && /unexpected status: Evaluating$/.test(err.message);
}

function requireAsyncError(path, parent) {
  const stack = cjs.requireStack(parent);
  let message =
    'require() cannot be used on an ESM graph with top-level await. Use import() instead. To see where the' +
    ' top-level await comes from, use --experimental-print-required-tla.';
  message += `\nRequired module: ${path}`;
  if (stack.length) message += `\nRequire stack:\n- ${stack.join('\n- ')}`;
  return codedError(Error, 'ERR_REQUIRE_ASYNC_MODULE', message);
}

// require() of an ES module: evaluated synchronously, which fails for a graph with top-level
// await. Returns the namespace; one with a default export and no __esModule export gets
// `__esModule: true` (through a re-exporting module, as Node does), and a 'module.exports' export
// replaces it.
function requireESM(path, parent) {
  if (requiredESM.has(path)) return requiredESM.get(path);
  // Loading or linking (an import of it led here), or evaluating (its code, or code it runs,
  // require()s it).
  if (inProgress.has(path)) throw requireCycleError(path, parent);
  let record;
  let promise;
  try {
    record = linkESM(path, true);
    promise = ops.moduleEvaluate(record);
  } catch (err) {
    throw isEvaluatingError(err) ? requireCycleError(path, parent) : err;
  }
  const state = ops.promiseState(promise);
  // Pending means top-level await. SpiderMonkey cannot tell before evaluating, so unlike in Node
  // the module has run up to its first await and the rest still runs; the promise is left
  // unhandled so an error it throws later is fatal, not lost.
  if (state === 'pending') throw requireAsyncError(path, parent);
  if (state === 'rejected') {
    // Thrown here instead, so not also an unhandled rejection.
    ops.promiseMarkHandled(promise);
    throw ops.promiseResult(promise);
  }
  const namespace = ops.moduleNamespace(record);
  let result = namespace;
  if (ObjectPrototypeHasOwnProperty(namespace, 'module.exports')) {
    result = namespace['module.exports'];
  } else if (ObjectPrototypeHasOwnProperty(namespace, 'default') && !ObjectPrototypeHasOwnProperty(namespace, '__esModule')) {
    const url = JSONStringify(recordInfo.get(record).url);
    const wrapper = ops.compileModule(
      `export * from ${url};\nexport { default } from ${url};\nexport const __esModule = true;\n`,
      `${recordInfo.get(record).url}#require`,
    );
    ops.moduleLink(wrapper);
    ops.moduleEvaluate(wrapper);
    result = ops.moduleNamespace(wrapper);
  }
  requiredESM.set(path, result);
  return result;
}

// The main ES module's record and evaluation promise, once it runs.
let mainRecord = null;
let mainEvaluation = null;

// Runs the main script as an ES module. Its evaluation promise is otherwise left alone: a
// rejection is an unhandled rejection, which is fatal. Node evaluates the main module inside the
// microtask queue, so the promise jobs it queues all run before its first process.nextTick.
function runMain(path) {
  mainRecord = linkESM(path, false);
  mainEvaluation = ops.moduleEvaluate(mainRecord);
  ops.runMicrotasks();
}

// The main module's URL if its evaluation is still pending (a top-level await that never
// settled), else null.
function unsettledMain() {
  if (mainEvaluation === null || ops.promiseState(mainEvaluation) !== 'pending') return null;
  return recordInfo.get(mainRecord).url;
}

Object.assign(module.exports, {
  importModule,
  importMeta,
  requireESM,
  runMain,
  unsettledMain,
});
