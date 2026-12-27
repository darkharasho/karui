'use strict';

// node:fs: the sync and callback forms (fs.promises is node/fs_promises.js). Each call checks
// its arguments as Node does (internal/fs/utils.js `calls`), then runs an op (src/ops/fs.rs):
// `fsX` on this thread for the sync form, `fsXAsync` on the blocking pool for the callback form,
// whose callback runs in a later tick.
//
// Not here yet: watch/watchFile, opendir/Dir, glob, statfs, readv/writev, chown and the f*/l*
// variants of chmod/utimes, and `bigint` stats (which throw
// ERR_FEATURE_UNAVAILABLE_ON_PLATFORM).

const utils = require('internal/fs/utils');
const cp = require('internal/fs/cp');
const { validateFunction } = require('internal/validators');

const {
  calls,
  call,
  callAsync,
  callback,
  makeCallback,
  constants,
  getValidatedFd,
  getValidatedPath,
  readArgs,
  writeArgs,
  copyInto,
  lazy,
  Stats,
  Dirent,
} = utils;

const fs = module.exports;

// The sync and callback forms of each call in the table.
function define(name, spec, syncName = `${name}Sync`) {
  fs[syncName] = {
    [syncName](...args) {
      return utils.runSync(spec, args);
    },
  }[syncName];
  fs[name] = {
    [name](...args) {
      // The callback is the last argument; optional ones before it may be left out.
      const cb = typeof args[args.length - 1] === 'function' ? args.pop() : args[spec.arity];
      makeCallback(cb);
      callback(utils.runAsync(spec, args.slice(0, spec.arity)), cb);
    },
  }[name];
}

for (const name of Object.keys(calls)) {
  if (name !== 'realpathNative' && name !== 'readdirPromises') define(name, calls[name]);
}

// realpath.native and realpathSync.native: the OS's realpath.
fs.realpath.native = function native(...args) {
  const cb = typeof args[args.length - 1] === 'function' ? args.pop() : args[2];
  makeCallback(cb);
  callback(utils.runAsync(calls.realpathNative, args.slice(0, 2)), cb);
};
fs.realpathSync.native = function native(...args) {
  return utils.runSync(calls.realpathNative, args);
};

// statSync/lstatSync({ throwIfNoEntry: false }): undefined for a missing path.
for (const name of ['statSync', 'lstatSync']) {
  const plain = fs[name];
  fs[name] = {
    [name](path, options = { bigint: false, throwIfNoEntry: true }) {
      try {
        return plain(path, options);
      } catch (err) {
        if (options?.throwIfNoEntry === false && (err.code === 'ENOENT' || err.code === 'ENOTDIR')) return undefined;
        throw err;
      }
    },
  }[name];
}

function existsSync(path) {
  try {
    path = getValidatedPath(path);
  } catch {
    return false;
  }
  try {
    call('fsAccess', path, constants.F_OK);
    return true;
  } catch {
    return false;
  }
}

function exists(path, cb) {
  validateFunction(cb, 'cb');
  try {
    path = getValidatedPath(path);
  } catch {
    process.nextTick(cb, false);
    return;
  }
  callAsync('fsAccess', path, constants.F_OK).then(
    () => process.nextTick(cb, true),
    () => process.nextTick(cb, false),
  );
}

// --- read and write on descriptors ------------------------------------------------------------

function readSync(fd, buffer, offsetOrOptions, length, position) {
  const a = readArgs(fd, buffer, offsetOrOptions, length, position);
  if (a.empty) return 0;
  return copyInto(buffer, a.offset, call('fsRead', fd, a.length, a.position));
}

// read(fd, buffer, offset, length, position, cb), read(fd, buffer, options, cb),
// read(fd, options, cb) or read(fd, cb): cb(err, bytesRead, buffer).
function read(fd, buffer, offsetOrOptions, length, position, cb) {
  getValidatedFd(fd);
  let offset = offsetOrOptions;
  if (arguments.length <= 4) {
    let params = null;
    if (arguments.length === 4) {
      cb = length;
      params = offsetOrOptions;
    } else if (arguments.length === 3) {
      if (!ArrayBuffer.isView(buffer)) {
        params = buffer;
        ({ buffer = lazy.Buffer.alloc(16384) } = params ?? {});
      }
      cb = offsetOrOptions;
    } else {
      cb = buffer;
      buffer = lazy.Buffer.alloc(16384);
    }
    ({ offset = 0, length = buffer?.byteLength - offset, position = null } = params ?? {});
  }
  // The buffer is checked before the callback, as in Node.
  if (!ArrayBuffer.isView(buffer)) {
    throw new (require('internal/errors').codes.ERR_INVALID_ARG_TYPE)('buffer', ['Buffer', 'TypedArray', 'DataView'], buffer);
  }
  validateFunction(cb, 'cb');
  const a = readArgs(fd, buffer, offset, length, position);
  if (a.empty) {
    process.nextTick(cb, null, 0, buffer);
    return;
  }
  callAsync('fsRead', fd, a.length, a.position).then(
    (bytes) => process.nextTick(cb, null, copyInto(buffer, a.offset, bytes), buffer),
    (err) => process.nextTick(cb, err),
  );
}

function writeSync(fd, data, offsetOrOptions, length, position) {
  const a = writeArgs(fd, data, offsetOrOptions, length, position);
  return call('fsWrite', fd, a.bytes, a.position);
}

// write(fd, buffer, offset?, length?, position?, cb), write(fd, buffer, options, cb) or
// write(fd, string, position?, encoding?, cb): cb(err, bytesWritten, buffer or string).
function write(fd, data, ...rest) {
  const cb = rest.pop();
  validateFunction(cb, 'cb');
  const a = writeArgs(fd, data, ...rest);
  callAsync('fsWrite', fd, a.bytes, a.position).then(
    (n) => process.nextTick(cb, null, n, data),
    (err) => process.nextTick(cb, err),
  );
}

// --- cp ----------------------------------------------------------------------------------------

// The calls cp's algorithm makes, sync.
function statOrNull(stat) {
  return (path) => {
    try {
      return stat(path);
    } catch (err) {
      if (err.code === 'ENOENT') return null;
      throw err;
    }
  };
}

function cpSyncCalls(opts) {
  return {
    filter: (src, dest) => opts.filter(src, dest),
    stat: fs.statSync,
    lstat: fs.lstatSync,
    statOrNull: statOrNull(fs.statSync),
    lstatOrNull: statOrNull(fs.lstatSync),
    mkdir: fs.mkdirSync,
    readdir: fs.readdirSync,
    copyFile: fs.copyFileSync,
    chmod: fs.chmodSync,
    utimes: fs.utimesSync,
    readlink: fs.readlinkSync,
    symlink: fs.symlinkSync,
    unlink: fs.unlinkSync,
  };
}

function cpSync(src, dest, options) {
  const opts = cp.validateCpOptions(options);
  src = getValidatedPath(src, 'src');
  dest = getValidatedPath(dest, 'dest');
  cp.runSync(cp.cpFn(src, dest, opts, lazy.path, true), cpSyncCalls(opts));
}

function cpCallback(src, dest, options, cb) {
  if (typeof options === 'function') {
    cb = options;
    options = undefined;
  }
  validateFunction(cb, 'cb');
  const opts = cp.validateCpOptions(options);
  src = getValidatedPath(src, 'src');
  dest = getValidatedPath(dest, 'dest');
  callback(require('fs/promises').cp(src, dest, opts), cb);
}

// --- streams ----------------------------------------------------------------------------------

function createReadStream(path, options) {
  return new fs.ReadStream(path, options);
}

function createWriteStream(path, options) {
  return new fs.WriteStream(path, options);
}

Object.assign(fs, {
  createReadStream,
  createWriteStream,
  existsSync,
  exists,
  readSync,
  read,
  writeSync,
  write,
  cpSync,
  cp: cpCallback,
  constants,
  // Calling the constructor is deprecated in Node; the instances fs makes come from Stats itself.
  Stats: require('util').deprecate(Stats, 'fs.Stats constructor is deprecated.', 'DEP0180'),
  Dirent,
});

let promises;
Object.defineProperty(fs, 'promises', {
  get() {
    promises ??= require('fs/promises');
    return promises;
  },
  enumerable: true,
  configurable: true,
});

// The stream classes, loaded when first used. Libraries such as graceful-fs replace them.
for (const [name, className] of [
  ['ReadStream', 'ReadStream'],
  ['WriteStream', 'WriteStream'],
  ['FileReadStream', 'ReadStream'],
  ['FileWriteStream', 'WriteStream'],
]) {
  let value;
  Object.defineProperty(fs, name, {
    get() {
      value ??= require('internal/fs/streams')[className];
      return value;
    },
    set(replacement) {
      value = replacement;
    },
    enumerable: true,
    configurable: true,
  });
}
