// Copyright Node.js contributors. All rights reserved.
//
// Permission is hereby granted, free of charge, to any person obtaining a copy
// of this software and associated documentation files (the "Software"), to
// deal in the Software without restriction, including without limitation the
// rights to use, copy, modify, merge, publish, distribute, sublicense, and/or
// sell copies of the Software, and to permit persons to whom the Software is
// furnished to do so, subject to the following conditions:
//
// The above copyright notice and this permission notice shall be included in
// all copies or substantial portions of the Software.
//
// THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
// IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
// FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
// AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
// LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING
// FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS
// IN THE SOFTWARE.

'use strict';

// What node:fs and node:fs/promises share: argument checks, flags, options, Stats, Dirent and
// turning op errors into Node's errors. Stats, Dirent, stringToFlags, toUnixTimestamp and the
// option handling are adapted from Node v24.22.3 lib/internal/fs/utils.js; the rest is ours.
// Changes: Stats are built from the ops' arrays, no BigIntStats, no Buffer-encoded names.

const { ops } = internal;
const { fromOpError, codes, systemError } = require('internal/errors');
const { validateAbortSignal, validateInteger, validateFunction } = require('internal/validators');
const { isUint8Array, isDate } = require('node/util_types');

const { ERR_INVALID_ARG_TYPE, ERR_INVALID_ARG_VALUE, ERR_OUT_OF_RANGE } = codes;

const constants = Object.freeze(Object.setPrototypeOf(ops.fsConstants(), null));
const { O_RDONLY, O_WRONLY, O_RDWR, O_CREAT, O_TRUNC, O_APPEND, O_EXCL, S_IFMT, S_IFREG, S_IFDIR, S_IFCHR, S_IFLNK } =
  constants;
const O_SYNC = constants.O_SYNC ?? 0;
// Windows has no S_IFBLK, S_IFIFO or S_IFSOCK; Node uses the POSIX values and reports false.
const S_IFBLK = constants.S_IFBLK ?? 0o060000;
const S_IFIFO = constants.S_IFIFO ?? 0o010000;
const S_IFSOCK = constants.S_IFSOCK ?? 0o140000;

const isWindows = process.platform === 'win32';

let lazyLoader;
function builtin(name) {
  lazyLoader ??= require('internal/loader');
  return lazyLoader.requireBuiltin(name);
}
const lazy = {
  get Buffer() {
    return builtin('buffer').Buffer;
  },
  get path() {
    return builtin('path');
  },
  get url() {
    return builtin('url');
  },
};

// --- Errors ------------------------------------------------------------------------------------

const kEISDIR = 21;

// An op's raw error as Node's error: a system error (`ENOENT: ..., open '/x'`), Node's
// SystemError for the ERR_FS_* codes the ops make, or the coded error as is.
function toError(raw) {
  if (raw === null || typeof raw !== 'object' || raw instanceof Error) return raw;
  if (raw.code === 'ERR_FS_EISDIR') {
    return systemError('ERR_FS_EISDIR', 'Path is a directory', {
      code: 'EISDIR',
      message: raw.message,
      path: raw.path,
      syscall: raw.syscall,
      errno: kEISDIR,
    });
  }
  return fromOpError(raw);
}

// Calls `ops[name](...args)`, throwing Node's error.
function call(name, ...args) {
  try {
    return ops[name](...args);
  } catch (raw) {
    throw toError(raw);
  }
}

// Runs `ops[name + 'Async'](...args)`; a Promise of the result, rejected with Node's error.
function callAsync(name, ...args) {
  return ops[`${name}Async`](...args).then(undefined, (raw) => {
    throw toError(raw);
  });
}

// Calls back `cb(err)` or `cb(null, map(result))` in a later tick, so a throwing callback is an
// uncaught exception, as in Node.
// As in Node, a call with no result (undefined) calls back with the error argument only.
function callback(promise, cb, map = (v) => v) {
  promise.then(
    (result) => {
      const value = map(result);
      if (value === undefined) process.nextTick(cb, null);
      else process.nextTick(cb, null, value);
    },
    (err) => process.nextTick(cb, err),
  );
}

function makeCallback(cb) {
  validateFunction(cb, 'cb');
  return cb;
}

// --- Arguments ---------------------------------------------------------------------------------

function isURL(value) {
  return value != null && typeof value === 'object' && value.href !== undefined && value.protocol !== undefined &&
    value.auth === undefined && value.path === undefined;
}

// A path argument (string, Buffer/Uint8Array or file: URL) as a string.
function getValidatedPath(value, name = 'path') {
  let path = isURL(value) ? lazy.url.fileURLToPath(value) : value;
  if (typeof path !== 'string') {
    if (!isUint8Array(path)) throw new ERR_INVALID_ARG_TYPE(name, ['string', 'Buffer', 'URL'], value);
    path = lazy.Buffer.from(path.buffer, path.byteOffset, path.byteLength).toString();
  }
  if (path.includes('\u0000')) {
    throw new ERR_INVALID_ARG_VALUE(name, value, 'must be a string, Uint8Array, or URL without null bytes');
  }
  return path;
}

function getValidatedFd(fd, name = 'fd') {
  validateInteger(fd, name, 0, 2147483647);
  return fd;
}

function stringToFlags(flags, name = 'flags') {
  if (typeof flags === 'number') return flags;
  if (flags == null) return O_RDONLY;
  switch (flags) {
    case 'r': return O_RDONLY;
    case 'rs':
    case 'sr': return O_RDONLY | O_SYNC;
    case 'r+': return O_RDWR;
    case 'rs+':
    case 'sr+': return O_RDWR | O_SYNC;
    case 'w': return O_TRUNC | O_CREAT | O_WRONLY;
    case 'wx':
    case 'xw': return O_TRUNC | O_CREAT | O_WRONLY | O_EXCL;
    case 'w+': return O_TRUNC | O_CREAT | O_RDWR;
    case 'wx+':
    case 'xw+': return O_TRUNC | O_CREAT | O_RDWR | O_EXCL;
    case 'a': return O_APPEND | O_CREAT | O_WRONLY;
    case 'ax':
    case 'xa': return O_APPEND | O_CREAT | O_WRONLY | O_EXCL;
    case 'as':
    case 'sa': return O_APPEND | O_CREAT | O_WRONLY | O_SYNC;
    case 'a+': return O_APPEND | O_CREAT | O_RDWR;
    case 'ax+':
    case 'xa+': return O_APPEND | O_CREAT | O_RDWR | O_EXCL;
    case 'as+':
    case 'sa+': return O_APPEND | O_CREAT | O_RDWR | O_SYNC;
  }
  throw new ERR_INVALID_ARG_VALUE(name, flags);
}

const octalReg = /^[0-7]+$/;
const modeDesc = 'must be a 32-bit unsigned integer or an octal string';

function parseFileMode(value, name, def) {
  value ??= def;
  if (typeof value === 'string') {
    if (!octalReg.test(value)) throw new ERR_INVALID_ARG_VALUE(name, value, modeDesc);
    value = Number.parseInt(value, 8);
  }
  validateInteger(value, name, 0, 4294967295);
  return value;
}

function toUnixTimestamp(time, name = 'time') {
  if (typeof time === 'string' && +time == time) return +time; // eslint-disable-line eqeqeq
  if (Number.isFinite(time)) {
    if (time < 0) return Date.now() / 1000;
    return time;
  }
  if (isDate(time)) return time.getTime() / 1000;
  throw new ERR_INVALID_ARG_TYPE(name, ['Date', 'Time in seconds'], time);
}

function assertEncoding(encoding) {
  if (encoding && !lazy.Buffer.isEncoding(encoding)) {
    throw new ERR_INVALID_ARG_VALUE('encoding', encoding, 'is invalid encoding');
  }
}

// Node's getOptions: a string is the encoding; null, undefined or a function means the defaults.
function getOptions(options, defaults = {}) {
  if (options == null || typeof options === 'function') return defaults;
  if (typeof options === 'string') {
    options = { ...defaults, encoding: options };
  } else if (typeof options !== 'object') {
    throw new ERR_INVALID_ARG_TYPE('options', ['string', 'Object'], options);
  }
  if (options.encoding !== 'buffer') assertEncoding(options.encoding);
  if (options.signal !== undefined) validateAbortSignal(options.signal, 'options.signal');
  return options;
}

// `bigint: true` is not supported: say so rather than return number stats.
function checkStatOptions(options, name = 'stat') {
  if (options?.bigint) {
    throw new codes.ERR_FEATURE_UNAVAILABLE_ON_PLATFORM(`${name} with { bigint: true }`);
  }
}

// --- Stats and Dirent --------------------------------------------------------------------------

function StatsBase(dev, mode, nlink, uid, gid, rdev, blksize, ino, size, blocks) {
  this.dev = dev;
  this.mode = mode;
  this.nlink = nlink;
  this.uid = uid;
  this.gid = gid;
  this.rdev = rdev;
  this.blksize = blksize;
  this.ino = ino;
  this.size = size;
  this.blocks = blocks;
}

StatsBase.prototype.isDirectory = function () {
  return this._checkModeProperty(S_IFDIR);
};
StatsBase.prototype.isFile = function () {
  return this._checkModeProperty(S_IFREG);
};
StatsBase.prototype.isBlockDevice = function () {
  return this._checkModeProperty(S_IFBLK);
};
StatsBase.prototype.isCharacterDevice = function () {
  return this._checkModeProperty(S_IFCHR);
};
StatsBase.prototype.isSymbolicLink = function () {
  return this._checkModeProperty(S_IFLNK);
};
StatsBase.prototype.isFIFO = function () {
  return this._checkModeProperty(S_IFIFO);
};
StatsBase.prototype.isSocket = function () {
  return this._checkModeProperty(S_IFSOCK);
};

function dateFromMs(ms) {
  return new Date(Math.round(Number(ms)));
}

function setOwnProperty(obj, key, value) {
  Object.defineProperty(obj, key, { value, writable: true, enumerable: true, configurable: true });
  return value;
}

const lazyDateFields = {};
for (const name of ['atime', 'mtime', 'ctime', 'birthtime']) {
  lazyDateFields[name] = {
    enumerable: true,
    configurable: true,
    get() {
      return setOwnProperty(this, name, dateFromMs(this[`${name}Ms`]));
    },
    set(value) {
      setOwnProperty(this, name, value);
    },
  };
}

function Stats(dev, mode, nlink, uid, gid, rdev, blksize, ino, size, blocks, atimeMs, mtimeMs, ctimeMs, birthtimeMs) {
  Reflect.apply(StatsBase, this, [dev, mode, nlink, uid, gid, rdev, blksize, ino, size, blocks]);
  this.atimeMs = atimeMs;
  this.mtimeMs = mtimeMs;
  this.ctimeMs = ctimeMs;
  this.birthtimeMs = birthtimeMs;
}

Object.setPrototypeOf(Stats.prototype, StatsBase.prototype);
Object.setPrototypeOf(Stats, StatsBase);
Object.defineProperties(Stats.prototype, lazyDateFields);

Stats.prototype._checkModeProperty = function (property) {
  if (isWindows && (property === S_IFIFO || property === S_IFBLK || property === S_IFSOCK)) {
    return false; // Some types are not available on Windows
  }
  return (this.mode & S_IFMT) === property;
};

// A Stats from an op's 14 numbers.
function statsFrom(fields) {
  return new Stats(...fields);
}

function StatFs(type, bsize, frsize, blocks, bfree, bavail, files, ffree) {
  Object.assign(this, { type, bsize, frsize, blocks, bfree, bavail, files, ffree });
}

const kType = Symbol('type');
const { UV_DIRENT_FILE, UV_DIRENT_DIR, UV_DIRENT_LINK, UV_DIRENT_FIFO, UV_DIRENT_SOCKET, UV_DIRENT_CHAR, UV_DIRENT_BLOCK } =
  constants;

class Dirent {
  constructor(name, type, path) {
    this.name = name;
    this.parentPath = path;
    this[kType] = type;
  }

  isDirectory() {
    return this[kType] === UV_DIRENT_DIR;
  }

  isFile() {
    return this[kType] === UV_DIRENT_FILE;
  }

  isBlockDevice() {
    return this[kType] === UV_DIRENT_BLOCK;
  }

  isCharacterDevice() {
    return this[kType] === UV_DIRENT_CHAR;
  }

  isSymbolicLink() {
    return this[kType] === UV_DIRENT_LINK;
  }

  isFIFO() {
    return this[kType] === UV_DIRENT_FIFO;
  }

  isSocket() {
    return this[kType] === UV_DIRENT_SOCKET;
  }
}

// --- Shared argument handling of the three forms -----------------------------------------------

function encodeName(name, encoding) {
  if (encoding === 'buffer') return lazy.Buffer.from(name);
  if (encoding && encoding !== 'utf8' && encoding !== 'utf-8') return lazy.Buffer.from(name).toString(encoding);
  return name;
}

// readFile's options -> [flags, encoding for the op (undefined: bytes)] and the decoding left
// to JS (utf16le, which a Rust string cannot hold exactly).
function readFileOptions(options) {
  options = getOptions(options, { flag: 'r' });
  const flags = stringToFlags(options.flag ?? 'r', 'options.flag');
  let encoding = options.encoding;
  if (encoding === 'buffer' || encoding == null) encoding = undefined;
  else encoding = lazy.Buffer.isEncoding(encoding) ? normalizeEncoding(encoding) : encoding;
  const inRust = encoding !== undefined && encoding !== 'utf16le' ? encoding : undefined;
  return { flags, opEncoding: inRust, jsEncoding: encoding === 'utf16le' ? encoding : undefined, signal: options.signal };
}

function normalizeEncoding(encoding) {
  const lower = `${encoding}`.toLowerCase();
  switch (lower) {
    case 'utf8':
    case 'utf-8':
      return 'utf8';
    case 'ucs2':
    case 'ucs-2':
    case 'utf16le':
    case 'utf-16le':
      return 'utf16le';
    case 'binary':
    case 'latin1':
      return 'latin1';
    default:
      return lower;
  }
}

// The bytes readFile's op returned as a Buffer (no copy), or decoded.
function readFileResult(result, jsEncoding) {
  if (typeof result === 'string') return result;
  const buffer = lazy.Buffer.from(result.buffer, result.byteOffset, result.byteLength);
  return jsEncoding ? buffer.toString(jsEncoding) : buffer;
}

// writeFile's data -> what the op takes: bytes, or a string (which the op writes as UTF-8).
function writeData(data, encoding) {
  if (typeof data === 'string') {
    const enc = encoding == null ? 'utf8' : normalizeEncoding(encoding);
    return enc === 'utf8' ? data : lazy.Buffer.from(data, enc);
  }
  if (ArrayBuffer.isView(data)) return data;
  throw new ERR_INVALID_ARG_TYPE('data', ['string', 'Buffer', 'TypedArray', 'DataView'], data);
}

function writeFileOptions(options, defaultFlag) {
  options = getOptions(options, { encoding: 'utf8', mode: 0o666, flag: defaultFlag });
  return {
    encoding: options.encoding,
    flags: stringToFlags(options.flag ?? defaultFlag, 'options.flag'),
    mode: parseFileMode(options.mode, 'mode', 0o666),
    signal: options.signal,
  };
}

function mkdirOptions(options) {
  let mode = 0o777;
  let recursive = false;
  if (typeof options === 'number' || typeof options === 'string') {
    mode = parseFileMode(options, 'mode');
  } else if (options) {
    if (options.recursive !== undefined) {
      recursive = options.recursive;
      if (typeof recursive !== 'boolean') throw new ERR_INVALID_ARG_TYPE('options.recursive', 'boolean', recursive);
    }
    if (options.mode !== undefined) mode = parseFileMode(options.mode, 'options.mode');
  }
  return { recursive, mode };
}

// rm's options, checked as Node's validateRmOptions does (before the path is looked at).
function rmOptions(options) {
  if (options === undefined) options = {};
  else if (options === null || typeof options !== 'object') throw new ERR_INVALID_ARG_TYPE('options', 'object', options);
  const force = options.force ?? false;
  const recursive = options.recursive ?? false;
  const maxRetries = options.maxRetries ?? 0;
  const retryDelay = options.retryDelay ?? 100;
  if (typeof force !== 'boolean') throw new ERR_INVALID_ARG_TYPE('options.force', 'boolean', force);
  if (typeof recursive !== 'boolean') throw new ERR_INVALID_ARG_TYPE('options.recursive', 'boolean', recursive);
  validateInteger(retryDelay, 'options.retryDelay', 0, 2147483647);
  validateInteger(maxRetries, 'options.maxRetries', 0, 4294967295);
  return [force, recursive, maxRetries, retryDelay];
}

// symlink's target as Node passes it on Windows, and the link type.
function symlinkArgs(target, path, type) {
  target = getValidatedPath(target, 'target');
  path = getValidatedPath(path);
  if (type != null && typeof type !== 'string') throw new ERR_INVALID_ARG_TYPE('type', 'string', type);
  if (isWindows) {
    if (type == null) {
      try {
        if ((ops.fsStat(lazy.path.resolve(path, '..', target))[1] & S_IFMT) === S_IFDIR) type = 'dir';
      } catch {
        // Not there (yet): a file link.
      }
    }
    if (type === 'junction') target = lazy.path.resolve(path, '..', target);
    else if (!lazy.path.isAbsolute(target)) target = target.replace(/\//g, '\\');
  }
  return [target, path, type ?? null];
}

// read(fd, buffer, offset, length, position) or read(fd, buffer, { offset, length, position }):
// the checked values, with `length` clamped as Node does.
function readArgs(fd, buffer, offsetOrOptions, length, position) {
  getValidatedFd(fd);
  if (!ArrayBuffer.isView(buffer)) throw new ERR_INVALID_ARG_TYPE('buffer', ['Buffer', 'TypedArray', 'DataView'], buffer);
  let offset = offsetOrOptions;
  if (offset !== null && typeof offset === 'object' && !ArrayBuffer.isView(offset)) {
    ({ offset = 0, length = buffer.byteLength - offset, position = null } = offset);
  }
  // From here as Node's fs.read and readSync check them.
  if (offset == null) offset = 0;
  else validateInteger(offset, 'offset', 0);
  length |= 0;
  position = readPosition(position, length);
  if (length === 0) return { offset, length, position: null, empty: true };
  if (buffer.byteLength === 0) throw new ERR_INVALID_ARG_VALUE('buffer', buffer, 'is empty and cannot be written');
  if (length < 0) throw new ERR_OUT_OF_RANGE('length', '>= 0', length);
  if (offset + length > buffer.byteLength) {
    throw new ERR_OUT_OF_RANGE('length', `<= ${buffer.byteLength - offset}`, length);
  }
  return { offset, length, position, empty: false };
}

// A read position as Node's validatePosition takes it: null (or -1) for the current position, an
// integer, or a bigint that leaves room for `length` bytes below 2^63.
function readPosition(position, length) {
  if (position == null || position === -1 || position === -1n) return null;
  if (typeof position === 'number') {
    validateInteger(position, 'position', -1);
    return position;
  }
  if (typeof position === 'bigint') {
    const maxPosition = 2n ** 63n - 1n - BigInt(length);
    if (!(position >= -1n && position <= maxPosition)) {
      throw new ERR_OUT_OF_RANGE('position', `>= -1 && <= ${maxPosition}`, position);
    }
    return Number(position);
  }
  throw new ERR_INVALID_ARG_TYPE('position', ['integer', 'bigint'], position);
}

function positionArg(position) {
  if (position == null || position === -1) return null;
  if (typeof position === 'bigint') return Number(position);
  validateInteger(position, 'position', -1);
  return position;
}

// The bytes of `bytes` (the op's result) copied into `buffer` at `offset`.
function copyInto(buffer, offset, bytes) {
  new Uint8Array(buffer.buffer, buffer.byteOffset, buffer.byteLength).set(bytes, offset);
  return bytes.length;
}

// A write position as Node takes it: anything but a non-negative safe integer is the descriptor's
// own position.
function writePosition(position) {
  return Number.isSafeInteger(position) && position >= 0 ? position : null;
}

// write(fd, buffer, offset?, length?, position?) or write(fd, string, position?, encoding?): the
// op's data and position.
function writeArgs(fd, data, offsetOrOptions, length, position) {
  getValidatedFd(fd);
  if (ArrayBuffer.isView(data)) {
    let offset = offsetOrOptions;
    if (offset !== null && typeof offset === 'object') {
      ({ offset = 0, length = data.byteLength - offset, position = null } = offset);
    }
    if (offset == null) offset = 0;
    else validateInteger(offset, 'offset', 0);
    if (typeof length !== 'number') length = data.byteLength - offset;
    validateInteger(length, 'length', 0, data.byteLength - offset);
    return { bytes: new Uint8Array(data.buffer, data.byteOffset + offset, length), position: writePosition(position) };
  }
  if (typeof data !== 'string') {
    throw new ERR_INVALID_ARG_TYPE('buffer', ['string', 'Buffer', 'TypedArray', 'DataView'], data);
  }
  // write(fd, string, position, encoding)
  const encoding = typeof length === 'string' ? normalizeEncoding(length) : 'utf8';
  return { bytes: encoding === 'utf8' ? data : lazy.Buffer.from(data, encoding), position: writePosition(offsetOrOptions) };
}

// --- The calls with sync, callback and promise forms --------------------------------------------
//
// name -> { op, arity, prepare }: `prepare(...args)` checks the arguments (all but the callback;
// `arity` is how many the callback form takes before it) and returns `{ args, finish }`, the op's
// arguments and what turns its result into the call's (default: as is). fs.js and fs_promises.js
// make each form from these.

const nothing = () => undefined;
const toStats = (fields) => statsFrom(fields);

function accessMode(mode) {
  if (mode === undefined) return constants.F_OK;
  validateInteger(mode, 'mode', 0, 7);
  return mode;
}

function copyMode(mode) {
  if (mode === undefined) return 0;
  validateInteger(mode, 'mode', 0, 7);
  return mode;
}

// A descriptor when it is an int32, as in Node; otherwise a path.
function pathOrFd(value) {
  return value === (value | 0) ? getValidatedFd(value) : getValidatedPath(value);
}

function writeFileCall(defaultFlag) {
  return (path, data, options) => {
    const o = writeFileOptions(options, defaultFlag);
    const target = pathOrFd(path);
    return {
      args: [target, writeData(data, o.encoding), typeof target === 'number' ? 0 : o.flags, o.mode],
      finish: nothing,
      signal: o.signal,
      openSignal: typeof target === 'number' ? undefined : o.signal,
    };
  };
}

function statCall(path, options) {
  checkStatOptions(options);
  return { args: [getValidatedPath(path)], finish: toStats };
}

function readdirCall(followLinks) {
  return {
    op: 'fsReaddir',
    arity: 2,
    prepare: (path, options) => {
      options = getOptions(options);
      path = getValidatedPath(path);
      const withFileTypes = Boolean(options.withFileTypes);
      const encoding = options.encoding;
      const finish = (entries) =>
        entries.map(([dir, name, type]) => {
          if (withFileTypes) {
            return new Dirent(encodeName(name, encoding), type, dir === '' ? path : lazy.path.join(path, dir));
          }
          return encodeName(dir === '' ? name : lazy.path.join(dir, name), encoding);
        });
      return { args: [path, withFileTypes, Boolean(options.recursive), followLinks], finish };
    },
  };
}

const calls = {
  access: { op: 'fsAccess', arity: 2, prepare: (path, mode) => ({ args: [getValidatedPath(path), accessMode(mode)], finish: nothing }) },
  appendFile: { op: 'fsWriteFile', arity: 3, prepare: writeFileCall('a') },
  chmod: { op: 'fsChmod', arity: 2, prepare: (path, mode) => ({ args: [getValidatedPath(path), parseFileMode(mode, 'mode')], finish: nothing }) },
  close: { op: 'fsClose', arity: 1, prepare: (fd) => ({ args: [getValidatedFd(fd)], finish: nothing }) },
  copyFile: {
    op: 'fsCopyFile',
    arity: 3,
    prepare: (src, dest, mode) => ({ args: [getValidatedPath(src, 'src'), getValidatedPath(dest, 'dest'), copyMode(mode)], finish: nothing }),
  },
  fchmod: { op: 'fsFchmod', arity: 2, prepare: (fd, mode) => ({ args: [getValidatedFd(fd), parseFileMode(mode, 'mode')], finish: nothing }) },
  fdatasync: { op: 'fsFdatasync', arity: 1, prepare: (fd) => ({ args: [getValidatedFd(fd)], finish: nothing }) },
  fstat: {
    op: 'fsFstat',
    arity: 2,
    prepare: (fd, options) => {
      checkStatOptions(options);
      return { args: [getValidatedFd(fd)], finish: toStats };
    },
  },
  fsync: { op: 'fsFsync', arity: 1, prepare: (fd) => ({ args: [getValidatedFd(fd)], finish: nothing }) },
  ftruncate: {
    op: 'fsFtruncate',
    arity: 2,
    prepare: (fd, len = 0) => {
      validateInteger(len, 'len');
      return { args: [getValidatedFd(fd), Math.max(0, len)], finish: nothing };
    },
  },
  link: {
    op: 'fsLink',
    arity: 2,
    prepare: (existingPath, newPath) => ({ args: [getValidatedPath(existingPath, 'existingPath'), getValidatedPath(newPath, 'newPath')], finish: nothing }),
  },
  lstat: { op: 'fsLstat', arity: 2, prepare: statCall },
  mkdir: {
    op: 'fsMkdir',
    arity: 2,
    prepare: (path, options) => {
      const { recursive, mode } = mkdirOptions(options);
      path = getValidatedPath(path);
      // Node on Windows makes the directories through the namespaced path (\\?\C:\...), so a
      // recursive mkdir returns the first one made in that form; errors name the plain absolute
      // path.
      if (isWindows) return { args: [lazy.path.toNamespacedPath(path), recursive, mode, lazy.path.resolve(path)] };
      return { args: [path, recursive, mode] };
    },
  },
  mkdtemp: {
    op: 'fsMkdtemp',
    arity: 2,
    prepare: (prefix, options) => {
      getOptions(options);
      return { args: [getValidatedPath(prefix, 'prefix')] };
    },
  },
  open: {
    op: 'fsOpen',
    arity: 3,
    prepare: (path, flags, mode) => ({ args: [getValidatedPath(path), stringToFlags(flags), parseFileMode(mode, 'mode', 0o666)] }),
  },
  readdir: readdirCall(true),
  // fs.promises.readdir: with withFileTypes, recursion does not go into links to directories.
  readdirPromises: readdirCall(false),
  readFile: {
    op: 'fsReadFile',
    arity: 2,
    prepare: (path, options) => {
      const o = readFileOptions(options);
      const target = pathOrFd(path);
      return {
        args: [target, o.flags, o.opEncoding],
        finish: (result) => readFileResult(result, o.jsEncoding),
        signal: o.signal,
        openSignal: typeof target === 'number' ? undefined : o.signal,
      };
    },
  },
  readlink: {
    op: 'fsReadlink',
    arity: 2,
    prepare: (path, options) => {
      const { encoding } = getOptions(options);
      return { args: [getValidatedPath(path, 'oldPath')], finish: (name) => encodeName(name, encoding) };
    },
  },
  // fs.realpath and realpathSync are Node's JavaScript walk (realpathWalk below), not an op.
  realpath: {
    arity: 2,
    prepare: (path, options) => {
      const { encoding } = getOptions(options);
      return { walk: realpathWalk(getValidatedPath(path)), finish: (name) => encodeName(name, encoding) };
    },
  },
  // realpath.native and fs.promises.realpath: the OS's realpath.
  realpathNative: {
    op: 'fsRealpath',
    arity: 2,
    prepare: (path, options) => {
      const { encoding } = getOptions(options);
      return { args: [getValidatedPath(path)], finish: (name) => encodeName(name, encoding) };
    },
  },
  rename: {
    op: 'fsRename',
    arity: 2,
    prepare: (oldPath, newPath) => ({ args: [getValidatedPath(oldPath, 'oldPath'), getValidatedPath(newPath, 'newPath')], finish: nothing }),
  },
  rm: {
    op: 'fsRm',
    arity: 2,
    prepare: (path, options) => {
      const [force, recursive, maxRetries, retryDelay] = rmOptions(options);
      return { args: [getValidatedPath(path), recursive, force, maxRetries, retryDelay], finish: nothing };
    },
  },
  // `recursive` (deprecated in Node) removes the tree, as rm does.
  rmdir: {
    op: 'fsRmdir',
    arity: 2,
    prepare: (path, options) => {
      path = getValidatedPath(path);
      if (options?.recursive) {
        const [, , maxRetries, retryDelay] = rmOptions({ ...options, force: false });
        return { op: 'fsRm', args: [path, true, false, maxRetries, retryDelay], finish: nothing };
      }
      return { args: [path], finish: nothing };
    },
  },
  stat: { op: 'fsStat', arity: 2, prepare: statCall },
  statfs: {
    op: 'fsStatfs',
    arity: 2,
    prepare: (path, options) => {
      checkStatOptions(options, 'statfs');
      return { args: [getValidatedPath(path)], finish: (fields) => new StatFs(...fields) };
    },
  },
  symlink: { op: 'fsSymlink', arity: 3, prepare: (target, path, type) => ({ args: symlinkArgs(target, path, type), finish: nothing }) },
  truncate: {
    op: 'fsTruncate',
    arity: 2,
    prepare: (path, len = 0) => {
      validateInteger(len, 'len');
      if (typeof path === 'number') return { op: 'fsFtruncate', args: [getValidatedFd(path), Math.max(0, len)], finish: nothing };
      return { args: [getValidatedPath(path), Math.max(0, len)], finish: nothing };
    },
  },
  unlink: { op: 'fsUnlink', arity: 1, prepare: (path) => ({ args: [getValidatedPath(path)], finish: nothing }) },
  utimes: {
    op: 'fsUtimes',
    arity: 3,
    prepare: (path, atime, mtime) => ({
      args: [getValidatedPath(path), toUnixTimestamp(atime), toUnixTimestamp(mtime)],
      finish: nothing,
    }),
  },
  writeFile: { op: 'fsWriteFile', arity: 3, prepare: writeFileCall('w') },
};

// Runs a call synchronously.
function runSync(spec, args) {
  const prepared = spec.prepare(...args);
  checkAborted(prepared.signal);
  const result = prepared.walk ? driveSync(prepared.walk, walkCalls) : call(prepared.op ?? spec.op, ...prepared.args);
  return prepared.finish ? prepared.finish(result) : result;
}

// Runs a call on the blocking pool: a Promise of its result.
function runAsync(spec, args) {
  const prepared = spec.prepare(...args);
  if (prepared.signal?.aborted) return Promise.reject(abortError(prepared.signal));
  let promise = prepared.walk ? driveAsync(prepared.walk, walkCallsAsync) : callAsync(prepared.op ?? spec.op, ...prepared.args);
  // Given a path, Node opens the file before it checks the signal and reads or writes; the op
  // does it all at once, so a signal aborted meanwhile rejects the call once the op is done.
  // (Given a descriptor, Node checks only at the start, as above.)
  const signal = prepared.openSignal;
  if (signal) {
    promise = promise.then((result) => {
      checkAborted(signal);
      return result;
    });
  }
  return prepared.finish ? promise.then(prepared.finish) : promise;
}

// --- Generators of fs calls --------------------------------------------------------------------
//
// cp and realpath are written once for the sync and async forms: a generator yields each call
// it needs as `[name, ...args]` and is resumed with the result, or has the error thrown in.

// Runs `gen` with `fns[name](...args)` called in turn; `check(name, result)` may throw.
function driveSync(gen, fns, check) {
  let step = gen.next();
  while (!step.done) {
    const [name, ...args] = step.value;
    let result;
    let error;
    let failed = false;
    try {
      result = fns[name](...args);
      check?.(name, result);
    } catch (err) {
      failed = true;
      error = err;
    }
    step = failed ? gen.throw(error) : gen.next(result);
  }
  return step.value;
}

// Runs `gen` awaiting `fns[name](...args)`.
async function driveAsync(gen, fns) {
  let step = gen.next();
  while (!step.done) {
    const [name, ...args] = step.value;
    let result;
    let error;
    let failed = false;
    try {
      result = await fns[name](...args);
    } catch (err) {
      failed = true;
      error = err;
    }
    step = failed ? gen.throw(error) : gen.next(result);
  }
  return step.value;
}

// The calls realpathWalk makes: raw stats arrays and link targets.
const walkCalls = {
  lstat: (path) => call('fsLstat', path),
  stat: (path) => call('fsStat', path),
  readlink: (path) => call('fsReadlink', path),
};
const walkCallsAsync = {
  lstat: (path) => callAsync('fsLstat', path),
  stat: (path) => callAsync('fsStat', path),
  readlink: (path) => callAsync('fsReadlink', path),
};

// Adapted from Node v24.22.3 lib/fs.js realpathSync (and its splitRoot, nextPart and
// getRealpathRootLstatPath). It walks the resolved path part by part with lstat, replacing each
// link with its target, so parts keep the spelling they were given (on Windows an 8.3 short
// name or a lower-case drive letter stays as it is, unlike the OS's realpath). Failures are
// lstat's. Changes: a generator over raw stats arrays; no realpath cache or permission check.
const splitRootRe = /^(?:[a-zA-Z]:|[\\/]{2}[^\\/]+[\\/][^\\/]+)?[\\/]*/;
const namespacedDriveRootRe = /^\\\\\?\\([a-zA-Z]:\\)$/;

function splitRoot(str) {
  if (isWindows) return splitRootRe.exec(str)[0];
  let i = 0;
  while (i < str.length && str[i] === '/') i++;
  return str.slice(0, i);
}

function nextPart(p, i) {
  if (!isWindows) return p.indexOf('/', i);
  for (; i < p.length; ++i) {
    if (p[i] === '\\' || p[i] === '/') return i;
  }
  return -1;
}

function rootLstatPath(path) {
  const match = namespacedDriveRootRe.exec(path);
  return match === null ? path : match[1];
}

function* realpathWalk(p) {
  p = lazy.path.resolve(p);
  const seenLinks = new Map();
  const knownHard = new Set();
  // Whether the last link resolved pointed at a pipe or socket, where the walk stops.
  let reachedPipeOrSocket = false;
  // The partial path so far with a trailing slash if any, the same without it (except at a root),
  // and the previous round's.
  let current;
  let base;
  let previous;
  current = base = splitRoot(p);
  let pos = current.length;
  // On Windows, check that the root exists.
  if (isWindows) {
    yield ['lstat', rootLstatPath(base)];
    knownHard.add(base);
  }
  while (pos < p.length) {
    const result = nextPart(p, pos);
    previous = current;
    if (result === -1) {
      const last = p.slice(pos);
      current += last;
      base = previous + last;
      pos = p.length;
    } else {
      current += p.slice(pos, result + 1);
      base = previous + p.slice(pos, result);
      pos = result + 1;
    }
    if (knownHard.has(base)) {
      if (reachedPipeOrSocket) break;
      continue;
    }
    const stats = yield ['lstat', base];
    if ((stats[1] & S_IFMT) !== S_IFLNK) {
      knownHard.add(base);
      continue;
    }
    // dev/ino are not unique on Windows, so links are not remembered there.
    let linkTarget = null;
    let id;
    if (!isWindows) {
      id = `${stats[0]}:${stats[7]}`;
      if (seenLinks.has(id)) linkTarget = seenLinks.get(id);
    }
    if (linkTarget === null) {
      const type = (yield ['stat', base])[1] & S_IFMT;
      reachedPipeOrSocket = type === S_IFIFO || type === S_IFSOCK;
      linkTarget = yield ['readlink', base];
    }
    const resolvedLink = lazy.path.resolve(previous, linkTarget);
    if (!isWindows) seenLinks.set(id, linkTarget);
    // Resolve the link, then start over.
    p = lazy.path.resolve(resolvedLink, p.slice(pos));
    current = base = splitRoot(p);
    pos = current.length;
    if (isWindows && !knownHard.has(base)) {
      yield ['lstat', rootLstatPath(base)];
      knownHard.add(base);
    }
  }
  return p;
}

function abortError(signal) {
  return new (require('internal/errors').AbortError)(undefined, { cause: signal.reason });
}

function checkAborted(signal) {
  if (signal?.aborted) throw abortError(signal);
}

module.exports = {
  constants,
  isWindows,
  lazy,
  toError,
  call,
  callAsync,
  callback,
  makeCallback,
  getValidatedPath,
  getValidatedFd,
  stringToFlags,
  parseFileMode,
  toUnixTimestamp,
  getOptions,
  checkStatOptions,
  Stats,
  statsFrom,
  Dirent,
  calls,
  runSync,
  runAsync,
  driveSync,
  driveAsync,
  encodeName,
  readFileOptions,
  readFileResult,
  writeData,
  writeFileOptions,
  mkdirOptions,
  rmOptions,
  symlinkArgs,
  readArgs,
  positionArg,
  copyInto,
  writeArgs,
  systemError,
};
