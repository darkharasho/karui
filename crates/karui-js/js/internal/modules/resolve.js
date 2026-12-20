'use strict';

// Module resolution, Node 24's rules: paths and file: URLs, package.json (`main`, `exports`,
// `type`), node_modules lookup, and the file access the loader needs. Used by internal/loader.js
// and internal/modules/{cjs,esm}.js.

const { ops, errors, primordials } = internal;
const { fromOpError } = errors;
const { ObjectKeys, ObjectPrototypeHasOwnProperty, JSONParse, JSONStringify } = primordials;
const loader = require('internal/loader');

let cwd = '';
let windows = false;
let sep = '/';

// Called by loader.init.
function configure(options) {
  cwd = options.cwd;
  windows = options.windows;
  sep = windows ? '\\' : '/';
}

function cwdPath() {
  return cwd;
}

// `dir` + separator + `name`
function joinPath(dir, name) {
  return `${dir}${sep}${name}`;
}

function codedError(Ctor, code, message) {
  const err = new Ctor(message);
  err.code = code;
  return err;
}

// --- paths (both separators on Windows) ---------------------------------------------------------

function isSep(ch) {
  return ch === '/' || (windows && ch === '\\');
}

// The root of an absolute path (`/`, `C:\`, `\\server\share\`), or '' for a relative one.
function rootOf(p) {
  if (!windows) return p[0] === '/' ? '/' : '';
  if (/^[A-Za-z]:[\\/]/.test(p)) return `${p.slice(0, 2)}\\`;
  const unc = /^[\\/]{2}[^\\/]+[\\/][^\\/]+/.exec(p);
  if (unc) return `${unc[0].replace(/\//g, '\\')}\\`;
  return isSep(p[0]) ? '\\' : '';
}

function isAbsolute(p) {
  return rootOf(p) !== '';
}

// `path.resolve(base, p)`: absolute and normalised.
function resolvePath(base, p) {
  const full = isAbsolute(p) ? p : `${base}${sep}${p}`;
  const root = rootOf(full);
  const parts = [];
  for (const part of full.slice(root.length).split(windows ? /[\\/]/ : '/')) {
    if (part === '' || part === '.') continue;
    if (part === '..') parts.pop();
    else parts.push(part);
  }
  return root + parts.join(sep);
}

function dirname(p) {
  const root = rootOf(p);
  let end = p.length;
  while (end > root.length && isSep(p[end - 1])) end--;
  while (end > root.length && !isSep(p[end - 1])) end--;
  while (end > root.length && isSep(p[end - 1])) end--;
  return end <= root.length ? root || '.' : p.slice(0, end);
}

function basename(p) {
  const parts = p.split(windows ? /[\\/]/ : '/').filter(Boolean);
  return parts.length ? parts[parts.length - 1] : '';
}

function extname(p) {
  const base = basename(p);
  const dot = base.lastIndexOf('.');
  return dot > 0 ? base.slice(dot) : '';
}

function pathToFileURL(p) {
  let pathname = p;
  let host = '';
  if (windows) {
    pathname = p.replace(/\\/g, '/');
    const unc = /^\/\/([^/]+)(\/.*)$/.exec(pathname);
    if (unc) [, host, pathname] = unc;
    else pathname = `/${pathname}`;
  }
  const encoded = encodeURI(pathname)
    .replace(/[?#]/g, encodeURIComponent)
    .replace(/%5B/g, '[')
    .replace(/%5D/g, ']');
  return `file://${host}${encoded}`;
}

function fileURLToPath(url) {
  const match = /^file:\/\/([^/]*)(\/[^?#]*)/i.exec(url);
  if (!match) throw codedError(TypeError, 'ERR_INVALID_URL', `Invalid URL: ${url}`);
  const [, host, pathname] = match;
  if (/%2f/i.test(pathname) || (windows && /%5c/i.test(pathname))) {
    throw codedError(TypeError, 'ERR_INVALID_FILE_URL_PATH', 'File URL path must not include encoded / characters');
  }
  const decoded = decodeURIComponent(pathname);
  if (!windows) return decoded;
  if (host && host !== 'localhost') return `\\\\${host}${decoded.replace(/\//g, '\\')}`;
  return decoded.slice(1).replace(/\//g, '\\');
}

// The directory relative specifiers are resolved against: the parent's, or the working directory.
function baseDir(parentPath) {
  return parentPath ? dirname(parentPath) : cwd;
}

// A referrer's script filename as a path: ESM filenames are file: URLs; anything else that is not
// an absolute path (`[eval]`, `node:internal/...`) has no directory.
function referrerPath(filename) {
  if (typeof filename !== 'string') return null;
  if (filename.startsWith('file:')) return fileURLToPath(filename);
  return isAbsolute(filename) ? filename : null;
}

// --- file system --------------------------------------------------------------------------------

function stat(p) {
  return ops.loaderStat(p);
}

function readFile(p) {
  try {
    return ops.loaderReadFile(p);
  } catch (raw) {
    throw fromOpError(raw);
  }
}

function realpath(p) {
  try {
    return ops.loaderRealpath(p);
  } catch {
    return p;
  }
}

function stripBOM(text) {
  return text.charCodeAt(0) === 0xfeff ? text.slice(1) : text;
}

// package.json contents by path, or null when there is none.
const packageJsonCache = new Map();

function readPackageJson(file) {
  if (packageJsonCache.has(file)) return packageJsonCache.get(file);
  let pkg = null;
  if (stat(file) === 'file') {
    try {
      pkg = JSONParse(stripBOM(readFile(file)));
    } catch (err) {
      throw codedError(Error, 'ERR_INVALID_PACKAGE_CONFIG', `Invalid package config ${file}: ${err.message}`);
    }
    if (pkg === null || typeof pkg !== 'object') pkg = {};
  }
  packageJsonCache.set(file, pkg);
  return pkg;
}

// The nearest package.json's `type` for a file, as Node decides how to run `.js`.
function packageType(file) {
  let dir = dirname(file);
  for (;;) {
    if (basename(dir) !== 'node_modules') {
      const pkg = readPackageJson(`${dir}${sep}package.json`);
      if (pkg) return pkg.type === 'module' ? 'module' : 'commonjs';
    }
    const parent = dirname(dir);
    if (parent === dir) return 'commonjs';
    dir = parent;
  }
}

function kindOf(file) {
  switch (extname(file)) {
    case '.mjs':
      return 'esm';
    case '.cjs':
      return 'cjs';
    case '.json':
      return 'json';
    case '.js':
      return packageType(file) === 'module' ? 'esm' : 'cjs';
    default:
      return 'cjs';
  }
}

// --- resolution ---------------------------------------------------------------------------------

const EXTENSIONS = ['.js', '.json', '.node'];

function isRelative(specifier) {
  return (
    specifier === '.' ||
    specifier === '..' ||
    specifier.startsWith('./') ||
    specifier.startsWith('../') ||
    (windows && (specifier.startsWith('.\\') || specifier.startsWith('..\\')))
  );
}

function tryFile(p) {
  return stat(p) === 'file' ? p : null;
}

// LOAD_AS_FILE: X, then X.js, X.json, X.node.
function tryExtensions(p) {
  if (tryFile(p)) return p;
  for (const ext of EXTENSIONS) {
    if (tryFile(p + ext)) return p + ext;
  }
  return null;
}

// LOAD_INDEX
function tryIndex(dir) {
  for (const ext of EXTENSIONS) {
    const file = `${dir}${sep}index${ext}`;
    if (tryFile(file)) return file;
  }
  return null;
}

// LOAD_AS_DIRECTORY: package.json `main` (as a file, then as a directory), then index.*.
function tryDirectory(dir) {
  if (stat(dir) !== 'dir') return null;
  const pkg = readPackageJson(`${dir}${sep}package.json`);
  if (pkg && typeof pkg.main === 'string' && pkg.main !== '') {
    const main = resolvePath(dir, pkg.main);
    const found = tryExtensions(main) || tryIndex(main);
    if (found) return found;
  }
  return tryIndex(dir);
}

// `@scope/name/sub` -> ['@scope/name', './sub']
function splitPackage(specifier) {
  const parts = specifier.split('/');
  const nameParts = specifier.startsWith('@') ? 2 : 1;
  if (parts.length < nameParts || parts.slice(0, nameParts).some((p) => p === '')) return null;
  const name = parts.slice(0, nameParts).join('/');
  const rest = parts.slice(nameParts).join('/');
  return [name, rest ? `./${rest}` : '.'];
}

function nodeModulesPaths(from) {
  const paths = [];
  let dir = from;
  for (;;) {
    if (basename(dir) !== 'node_modules') paths.push(`${dir}${sep}node_modules`);
    const parent = dirname(dir);
    if (parent === dir) return paths;
    dir = parent;
  }
}

function notExported(pkgDir, subpath) {
  const where = `${pkgDir}${sep}package.json`;
  const message =
    subpath === '.'
      ? `No "exports" main defined in ${where}`
      : `Package subpath '${subpath}' is not defined by "exports" in ${where}`;
  return codedError(Error, 'ERR_PACKAGE_PATH_NOT_EXPORTED', message);
}

function invalidTarget(pkgDir, key, target) {
  return codedError(
    Error,
    'ERR_INVALID_PACKAGE_TARGET',
    `Invalid "exports" target ${JSONStringify(target)} defined for '${key}' in the package config ${pkgDir}${sep}package.json`,
  );
}

// PACKAGE_TARGET_RESOLVE: a path, null (excluded), or undefined (no condition matched).
function resolveTarget(pkgDir, key, target, match, conditions) {
  if (typeof target === 'string') {
    if (!target.startsWith('./')) throw invalidTarget(pkgDir, key, target);
    const replaced = match === null ? target : target.replace(/\*/g, () => match);
    const resolved = resolvePath(pkgDir, replaced);
    if (resolved !== pkgDir && !resolved.startsWith(pkgDir + sep)) throw invalidTarget(pkgDir, key, target);
    return resolved;
  }
  if (Array.isArray(target)) {
    let lastError;
    for (const item of target) {
      try {
        const resolved = resolveTarget(pkgDir, key, item, match, conditions);
        if (resolved != null) return resolved;
      } catch (err) {
        if (err.code !== 'ERR_INVALID_PACKAGE_TARGET') throw err;
        lastError = err;
      }
    }
    if (lastError) throw lastError;
    return null;
  }
  if (target !== null && typeof target === 'object') {
    for (const condition of ObjectKeys(target)) {
      if (condition === 'default' || conditions.includes(condition)) {
        const resolved = resolveTarget(pkgDir, key, target[condition], match, conditions);
        if (resolved !== undefined) return resolved;
      }
    }
    return undefined;
  }
  return null;
}

// Which of two pattern keys is more specific (Node's PATTERN_KEY_COMPARE): negative if `a` is.
function comparePatternKeys(a, b) {
  const baseA = a.indexOf('*');
  const baseB = b.indexOf('*');
  const lengthA = baseA === -1 ? a.length : baseA + 1;
  const lengthB = baseB === -1 ? b.length : baseB + 1;
  if (lengthA !== lengthB) return lengthB - lengthA;
  return b.length - a.length;
}

// PACKAGE_EXPORTS_RESOLVE
function resolveExports(pkgDir, exports, subpath, mode) {
  // Node 24's conditions; `module-sync` is matched in both modes, as require() loads ES modules.
  const conditions = ['node', mode === 'import' ? 'import' : 'require', 'module-sync'];
  const keys = exports !== null && typeof exports === 'object' && !Array.isArray(exports) ? ObjectKeys(exports) : [];
  const hasSubpaths = keys.length > 0 && keys[0].startsWith('.');
  const map = hasSubpaths ? exports : { '.': exports };

  let resolved;
  if (ObjectPrototypeHasOwnProperty(map, subpath) && !subpath.includes('*')) {
    resolved = resolveTarget(pkgDir, subpath, map[subpath], null, conditions);
  } else {
    let bestKey = null;
    let bestMatch = null;
    for (const key of ObjectKeys(map)) {
      const star = key.indexOf('*');
      if (star === -1 || key.lastIndexOf('*') !== star) continue;
      const prefix = key.slice(0, star);
      const trailer = key.slice(star + 1);
      if (
        subpath.startsWith(prefix) &&
        subpath.length >= key.length &&
        subpath.endsWith(trailer) &&
        (bestKey === null || comparePatternKeys(key, bestKey) < 0)
      ) {
        bestKey = key;
        bestMatch = subpath.slice(star, subpath.length - trailer.length);
      }
    }
    if (bestKey !== null) resolved = resolveTarget(pkgDir, bestKey, map[bestKey], bestMatch, conditions);
  }
  if (resolved == null) throw notExported(pkgDir, subpath);
  return resolved;
}

function notFound(specifier, parentPath, mode, isPackage) {
  if (mode === 'import') {
    const from = parentPath || cwd;
    const message = isPackage
      ? `Cannot find package '${specifier}' imported from ${from}`
      : `Cannot find module '${specifier}' imported from ${from}`;
    return codedError(Error, 'ERR_MODULE_NOT_FOUND', message);
  }
  const err = codedError(Error, 'MODULE_NOT_FOUND', `Cannot find module '${specifier}'`);
  return err;
}

// A bare specifier through node_modules, from the parent's directory upwards.
function resolvePackage(specifier, parentPath, mode) {
  const split = splitPackage(specifier);
  if (!split) {
    throw codedError(TypeError, 'ERR_INVALID_MODULE_SPECIFIER', `Invalid module "${specifier}" imported from ${parentPath || cwd}`);
  }
  const [name, subpath] = split;
  for (const nodeModules of nodeModulesPaths(baseDir(parentPath))) {
    const pkgDir = `${nodeModules}${sep}${name.replace(/\//g, sep)}`;
    if (stat(pkgDir) !== 'dir') continue;
    const pkg = readPackageJson(`${pkgDir}${sep}package.json`);
    if (pkg && pkg.exports !== undefined && pkg.exports !== null) {
      const file = resolveExports(pkgDir, pkg.exports, subpath, mode);
      if (tryFile(file)) return file;
      throw notFound(mode === 'import' ? file : specifier, parentPath, mode, false);
    }
    const target = subpath === '.' ? pkgDir : resolvePath(pkgDir, subpath);
    const found =
      mode === 'import' && subpath !== '.' ? tryFile(target) : tryExtensions(target) || tryDirectory(target);
    if (found) return found;
    if (mode === 'import') throw notFound(subpath === '.' ? specifier : target, parentPath, mode, subpath === '.');
  }
  throw notFound(mode === 'import' ? name : specifier, parentPath, mode, mode === 'import');
}

function resolveFile(specifier, parentPath, mode) {
  if (mode === 'import') {
    let p = specifier;
    if (p.startsWith('file:')) {
      p = fileURLToPath(p);
    } else {
      p = decodeURIComponent(p.replace(/[?#].*$/, ''));
      p = resolvePath(baseDir(parentPath), p);
    }
    const kind = stat(p);
    if (kind === 'file') return p;
    if (kind === 'dir') {
      throw codedError(
        Error,
        'ERR_UNSUPPORTED_DIR_IMPORT',
        `Directory import '${p}' is not supported resolving ES modules imported from ${parentPath || cwd}`,
      );
    }
    throw notFound(p, parentPath, mode, false);
  }
  const p = resolvePath(baseDir(parentPath), specifier);
  const found = tryExtensions(p) || tryDirectory(p);
  if (!found) throw notFound(specifier, parentPath, mode, false);
  return found;
}

// resolve(specifier, parentPath, mode) -> { kind, path }. `path` is the built-in's name for a
// built-in, else the file's real path.
function resolve(specifier, parentPath, mode) {
  if (typeof specifier !== 'string') throw errors.invalidArgType('id', 'string', specifier);
  if (specifier === '') {
    throw codedError(TypeError, 'ERR_INVALID_ARG_VALUE', "The argument 'id' must be a non-empty string. Received ''");
  }
  if (specifier.startsWith('node:')) {
    const name = loader.builtinName(specifier);
    if (name === null) {
      const err = codedError(Error, 'ERR_UNKNOWN_BUILTIN_MODULE', `No such built-in module: ${specifier}`);
      throw err;
    }
    return { kind: 'builtin', path: name };
  }
  let file;
  if (isRelative(specifier) || isAbsolute(specifier) || (mode === 'import' && specifier.startsWith('file:'))) {
    file = resolveFile(specifier, parentPath, mode);
  } else {
    // Node looks for built-ins before node_modules, so a package cannot shadow one.
    const name = loader.builtinName(specifier);
    if (name !== null) return { kind: 'builtin', path: name };
    file = resolvePackage(specifier, parentPath, mode);
  }
  const path = realpath(file);
  return { kind: kindOf(path), path };
}

Object.assign(module.exports, {
  configure,
  cwdPath,
  joinPath,
  codedError,
  isAbsolute,
  isRelative,
  dirname,
  extname,
  pathToFileURL,
  fileURLToPath,
  referrerPath,
  readFile,
  stripBOM,
  nodeModulesPaths,
  resolve,
});
