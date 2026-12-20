'use strict';

// CommonJS: the `Module` class, `require` (with `resolve`, `cache` and `main`), `createRequire`,
// and running the main script or `-e` code as CommonJS. The wrapper is Node's
// `(exports, require, module, __filename, __dirname)`, compiled with ops.compileFunction.

const { ops, errors, primordials } = internal;
const { JSONParse, JSONStringify } = primordials;
const loader = require('internal/loader');
const esm = require('internal/modules/esm');
const {
  cwdPath,
  joinPath,
  codedError,
  isAbsolute,
  isRelative,
  dirname,
  extname,
  fileURLToPath,
  readFile,
  stripBOM,
  nodeModulesPaths,
  resolve,
} = require('internal/modules/resolve');

function Module(id = '', parent) {
  this.id = id;
  this.path = dirname(id);
  this.exports = {};
  this.filename = null;
  this.loaded = false;
  this.children = [];
  this.paths = [];
  if (parent) parent.children.push(this);
}

Module._cache = Object.create(null);
Module.Module = Module;
Module.isBuiltin = (name) => loader.isBuiltin(name);
Object.defineProperty(Module, 'builtinModules', { get: () => loader.builtinModules(), enumerable: true });

// The require stack Node puts in MODULE_NOT_FOUND errors: the parent, its parent, ...
function requireStack(parent) {
  const stack = [];
  for (let m = parent; m && m.filename; m = m.parent) stack.push(m.filename);
  return stack;
}

function withRequireStack(err, parent) {
  if (err.code === 'MODULE_NOT_FOUND' && !err.requireStack) {
    const stack = requireStack(parent);
    if (stack.length) err.message += `\nRequire stack:\n- ${stack.join('\n- ')}`;
    err.requireStack = stack;
  }
  return err;
}

function resolveFilename(request, parent) {
  try {
    return resolve(request, parent ? parent.filename : null, 'require');
  } catch (err) {
    throw withRequireStack(err, parent);
  }
}

function loadRequest(request, parent) {
  const { kind, path } = resolveFilename(request, parent);
  if (kind === 'builtin') return loader.requireBuiltin(path);
  if (kind === 'esm') return esm.requireESM(path, parent);
  const cached = Module._cache[path];
  if (cached) {
    if (parent && !parent.children.includes(cached)) parent.children.push(cached);
    return cached.exports;
  }
  return loadCJS(path, kind, parent).exports;
}

function loadCJS(path, kind, parent) {
  const module = new Module(path, parent);
  Object.defineProperty(module, 'parent', { value: parent, writable: true, enumerable: false, configurable: true });
  Module._cache[path] = module;
  try {
    module.load(path, kind);
  } catch (err) {
    delete Module._cache[path];
    if (parent) {
      const i = parent.children.indexOf(module);
      if (i >= 0) parent.children.splice(i, 1);
    }
    throw err;
  }
  return module;
}

Module.prototype.load = function moduleLoad(filename, kind) {
  this.filename = filename;
  this.paths = nodeModulesPaths(dirname(filename));
  if (kind === 'json') {
    try {
      this.exports = JSONParse(stripBOM(readFile(filename)));
    } catch (err) {
      err.message = `${filename}: ${err.message}`;
      throw err;
    }
  } else if (extname(filename) === '.node') {
    throw codedError(Error, 'ERR_DLOPEN_FAILED', 'ERR_DLOPEN_FAILED: Node-API addons arrive in stage 2');
  } else {
    this._compile(readFile(filename), filename);
  }
  this.loaded = true;
};

Module.prototype._compile = function moduleCompile(source, filename) {
  let body = stripBOM(source);
  if (body.startsWith('#!')) body = body.replace(/^#!.*/, '');
  const wrapper = ops.compileFunction(body, filename, ['exports', 'require', 'module', '__filename', '__dirname']);
  const require = makeRequire(this);
  return wrapper.call(this.exports, this.exports, require, this, filename, dirname(filename));
};

Module.prototype.require = function moduleRequire(id) {
  if (typeof id !== 'string') throw errors.invalidArgType('id', 'string', id);
  return loadRequest(id, this);
};

let mainModule;

function makeRequire(module) {
  const require = (id) => module.require(id);
  function resolveRequest(request) {
    const { kind, path } = resolveFilename(request, module);
    return kind === 'builtin' ? (request.startsWith('node:') ? request : path) : path;
  }
  resolveRequest.paths = (request) => {
    if (loader.builtinName(request) !== null) return null;
    if (isRelative(request)) return [module.path];
    return module.paths.length ? module.paths.slice() : nodeModulesPaths(cwdPath());
  };
  require.resolve = resolveRequest;
  require.main = mainModule;
  require.cache = Module._cache;
  return require;
}

// createRequire(filename | file URL)
function createRequire(filename) {
  const path = typeof filename === 'string' && filename.startsWith('file:') ? fileURLToPath(filename) : String(filename);
  if (!isAbsolute(path)) {
    throw codedError(
      TypeError,
      'ERR_INVALID_ARG_VALUE',
      `The argument 'filename' must be a file URL object, file URL string, or absolute path string. Received ${JSONStringify(filename)}`,
    );
  }
  const module = new Module(path, null);
  module.filename = path;
  module.paths = nodeModulesPaths(dirname(path));
  return makeRequire(module);
}
Module.createRequire = createRequire;

// Runs the main script as CommonJS.
function runMain(path, kind) {
  const module = new Module('.', null);
  module.path = dirname(path);
  Object.defineProperty(module, 'parent', { value: null, writable: true, enumerable: false, configurable: true });
  mainModule = module;
  Module._cache[path] = module;
  try {
    module.load(path, kind);
  } catch (err) {
    delete Module._cache[path];
    throw err;
  }
}

// `-e <code>`: CommonJS-style, with require() relative to the working directory.
function runEval(source) {
  const module = new Module('[eval]', null);
  module.filename = joinPath(cwdPath(), '[eval]');
  module.paths = nodeModulesPaths(cwdPath());
  const wrapper = ops.compileFunction(source, '[eval]', ['exports', 'require', 'module', '__filename', '__dirname']);
  wrapper.call(globalThis, module.exports, makeRequire(module), module, '[eval]', '.');
}

Object.assign(module.exports, {
  Module,
  requireStack,
  loadCJS,
  createRequire,
  runMain,
  runEval,
});
