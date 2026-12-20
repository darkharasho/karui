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

// fs.cp, fs.cpSync and fs.promises.cp. Adapted from Node v24.22.3 lib/internal/fs/cp/cp.js
// (itself a modified version of fs-extra's copy) and the option checks of
// lib/internal/fs/utils.js. Changes: one algorithm serves both forms. It is a generator that
// yields each file system call it needs as `[name, ...args]` and is resumed with the result (or
// has the error thrown in); runSync makes the calls in turn, runAsync awaits them (the
// drivers are in internal/fs/utils.js, which realpath also uses). The native
// fast paths of Node's cpSync are not used; filter and every option work the same in both forms.

const { codes, systemError } = require('internal/errors');
const { validateBoolean, validateFunction, validateInteger, validateObject } = require('internal/validators');
const { isPromise } = require('node/util_types');
const { driveSync, driveAsync } = require('internal/fs/utils');

const { ERR_INCOMPATIBLE_OPTION_PAIR, ERR_INVALID_RETURN_VALUE } = codes;

// os.constants.errno values, the same on Linux, macOS and Windows.
const EEXIST = 17;
const ENOTDIR = 20;
const EISDIR = 21;
const EINVAL = 22;

const PREFIXES = {
  ERR_FS_CP_DIR_TO_NON_DIR: 'Cannot overwrite non-directory with directory',
  ERR_FS_CP_EEXIST: 'Target already exists',
  ERR_FS_CP_EINVAL: 'Invalid src or dest',
  ERR_FS_CP_FIFO_PIPE: 'Cannot copy a FIFO pipe',
  ERR_FS_CP_NON_DIR_TO_DIR: 'Cannot overwrite directory with non-directory',
  ERR_FS_CP_SOCKET: 'Cannot copy a socket file',
  ERR_FS_CP_SYMLINK_TO_SUBDIRECTORY: 'Cannot overwrite symlink in subdirectory of self',
  ERR_FS_CP_UNKNOWN: 'Cannot copy an unknown file type',
  ERR_FS_EISDIR: 'Path is a directory',
};

function cpError(key, context) {
  return systemError(key, PREFIXES[key], context);
}

const defaultCpOptions = {
  dereference: false,
  errorOnExist: false,
  filter: undefined,
  force: true,
  preserveTimestamps: false,
  recursive: false,
  verbatimSymlinks: false,
  mode: 0,
};

function validateCpOptions(options) {
  if (options === undefined) return { ...defaultCpOptions };
  validateObject(options, 'options');
  options = { ...defaultCpOptions, ...options };
  validateBoolean(options.dereference, 'options.dereference');
  validateBoolean(options.errorOnExist, 'options.errorOnExist');
  validateBoolean(options.force, 'options.force');
  validateBoolean(options.preserveTimestamps, 'options.preserveTimestamps');
  validateBoolean(options.recursive, 'options.recursive');
  validateBoolean(options.verbatimSymlinks, 'options.verbatimSymlinks');
  validateInteger(options.mode, 'options.mode', 0, 7);
  if (options.dereference === true && options.verbatimSymlinks === true) {
    throw new ERR_INCOMPATIBLE_OPTION_PAIR('dereference', 'verbatimSymlinks');
  }
  if (options.filter !== undefined) validateFunction(options.filter, 'options.filter');
  return options;
}

// --- The algorithm -----------------------------------------------------------------------------
//
// Calls it yields: filter(src, dest), stat(p), lstat(p), statOrNull(p) and lstatOrNull(p) (null
// when p does not exist), mkdir(p, options), readdir(p), copyFile(src, dest, mode),
// chmod(p, mode), utimes(p, atime, mtime), readlink(p), symlink(target, p, type), unlink(p).

// `sync`: cpSync, whose first checks are Node's native ones, with their messages.
function* cpFn(src, dest, opts, path, sync = false) {
  if (sync) {
    if (opts.filter && !(yield ['filter', src, dest])) return;
    const destStat = yield* syncCheckPaths(src, dest, opts, path);
    return yield* checkParentDir(destStat, src, dest, opts, path);
  }
  const { srcStat, destStat, skipped } = yield* checkPaths(src, dest, opts, path);
  if (skipped) return;
  yield* checkParentPaths(src, srcStat, dest, path);
  yield* checkParentDir(destStat, src, dest, opts, path);
}

// Node's cpSync checks these natively (CpSyncCheckPaths) and throws plain coded Errors.
function nativeError(code, message) {
  const err = new Error(message);
  err.code = code;
  return err;
}

function* syncCheckPaths(src, dest, opts, path) {
  const statName = opts.dereference ? 'stat' : 'lstat';
  const srcStat = yield [statName, src];
  const destStat = yield [`${statName}OrNull`, dest];
  const srcIsDir = srcStat.isDirectory();
  if (destStat) {
    if (areIdentical(srcStat, destStat)) throw nativeError('ERR_FS_CP_EINVAL', `src and dest cannot be the same ${dest}`);
    if (srcIsDir && !destStat.isDirectory()) {
      throw nativeError('ERR_FS_CP_DIR_TO_NON_DIR', `Cannot overwrite non-directory ${dest} with directory ${src}`);
    }
    if (!srcIsDir && destStat.isDirectory()) {
      throw nativeError('ERR_FS_CP_NON_DIR_TO_DIR', `Cannot overwrite directory ${dest} with non-directory ${src}`);
    }
  }
  const srcDir = src.endsWith(path.sep) ? src : `${src}${path.sep}`;
  const intoSelf = () => nativeError('ERR_FS_CP_EINVAL', `Cannot copy ${srcDir} to a subdirectory of self ${dest}`);
  if (srcIsDir && dest.startsWith(srcDir)) throw intoSelf();
  try {
    yield* checkParentPaths(src, srcStat, dest, path);
  } catch (err) {
    if (err.code === 'ERR_FS_CP_EINVAL') throw intoSelf();
    throw err;
  }
  if (srcIsDir && !opts.recursive) {
    throw nativeError('ERR_FS_EISDIR', `Recursive option not enabled, cannot copy a directory: ${srcDir}`);
  }
  return destStat;
}

function* checkPaths(src, dest, opts, path) {
  if (opts.filter && !(yield ['filter', src, dest])) return { skipped: true };
  const statName = opts.dereference ? 'stat' : 'lstat';
  const srcStat = yield [statName, src];
  const destStat = yield [`${statName}OrNull`, dest];
  if (destStat) {
    if (areIdentical(srcStat, destStat)) {
      throw cpError('ERR_FS_CP_EINVAL', {
        message: 'src and dest cannot be the same',
        path: dest,
        syscall: 'cp',
        errno: EINVAL,
        code: 'EINVAL',
      });
    }
    if (srcStat.isDirectory() && !destStat.isDirectory()) {
      throw cpError('ERR_FS_CP_DIR_TO_NON_DIR', {
        message: `cannot overwrite non-directory ${dest} with directory ${src}`,
        path: dest,
        syscall: 'cp',
        errno: EISDIR,
        code: 'EISDIR',
      });
    }
    if (!srcStat.isDirectory() && destStat.isDirectory()) {
      throw cpError('ERR_FS_CP_NON_DIR_TO_DIR', {
        message: `cannot overwrite directory ${dest} with non-directory ${src}`,
        path: dest,
        syscall: 'cp',
        errno: ENOTDIR,
        code: 'ENOTDIR',
      });
    }
  }
  if (srcStat.isDirectory() && isSrcSubdir(src, dest, path)) {
    throw cpError('ERR_FS_CP_EINVAL', {
      message: `cannot copy ${src} to a subdirectory of self ${dest}`,
      path: dest,
      syscall: 'cp',
      errno: EINVAL,
      code: 'EINVAL',
    });
  }
  return { srcStat, destStat, skipped: false };
}

function areIdentical(srcStat, destStat) {
  return destStat.ino && destStat.dev && destStat.ino === srcStat.ino && destStat.dev === srcStat.dev;
}

function* checkParentDir(destStat, src, dest, opts, path) {
  const destParent = path.dirname(dest);
  if (!(yield ['statOrNull', destParent])) yield ['mkdir', destParent, { recursive: true }];
  yield* getStatsForCopy(destStat, src, dest, opts, path);
}

// Whether dest's parent is src, checked by inode from the deepest parent up to src's parent or
// the root, so links are seen through.
function* checkParentPaths(src, srcStat, dest, path) {
  const srcParent = path.resolve(path.dirname(src));
  const destParent = path.resolve(path.dirname(dest));
  if (destParent === srcParent || destParent === path.parse(destParent).root) return;
  const destStat = yield ['statOrNull', destParent];
  if (!destStat) return;
  if (areIdentical(srcStat, destStat)) {
    throw cpError('ERR_FS_CP_EINVAL', {
      message: `cannot copy ${src} to a subdirectory of self ${dest}`,
      path: dest,
      syscall: 'cp',
      errno: EINVAL,
      code: 'EINVAL',
    });
  }
  yield* checkParentPaths(src, srcStat, destParent, path);
}

// Whether dest is src or under it, from the path strings only.
function isSrcSubdir(src, dest, path) {
  const split = (p) => path.resolve(p).split(path.sep).filter(Boolean);
  const destArr = split(dest);
  return split(src).every((cur, i) => destArr[i] === cur);
}

function* getStatsForCopy(destStat, src, dest, opts, path) {
  const srcStat = yield [opts.dereference ? 'stat' : 'lstat', src];
  if (srcStat.isDirectory() && opts.recursive) return yield* onDir(srcStat, destStat, src, dest, opts, path);
  if (srcStat.isDirectory()) {
    throw cpError('ERR_FS_EISDIR', {
      message: `${src} is a directory (not copied)`,
      path: src,
      syscall: 'cp',
      errno: EISDIR,
      code: 'EISDIR',
    });
  }
  if (srcStat.isFile() || srcStat.isCharacterDevice() || srcStat.isBlockDevice()) {
    return yield* onFile(srcStat, destStat, src, dest, opts);
  }
  if (srcStat.isSymbolicLink()) return yield* onLink(destStat, src, dest, opts, path);
  const kind = srcStat.isSocket() ? ['ERR_FS_CP_SOCKET', 'a socket file'] :
    srcStat.isFIFO() ? ['ERR_FS_CP_FIFO_PIPE', 'a FIFO pipe'] : ['ERR_FS_CP_UNKNOWN', 'an unknown file type'];
  throw cpError(kind[0], {
    message: `cannot copy ${kind[1]}: ${dest}`,
    path: dest,
    syscall: 'cp',
    errno: EINVAL,
    code: 'EINVAL',
  });
}

function* onFile(srcStat, destStat, src, dest, opts) {
  if (!destStat) return yield* copyFile(srcStat, src, dest, opts);
  if (opts.force) {
    yield ['unlink', dest];
    return yield* copyFile(srcStat, src, dest, opts);
  }
  if (opts.errorOnExist) {
    throw cpError('ERR_FS_CP_EEXIST', {
      message: `${dest} already exists`,
      path: dest,
      syscall: 'cp',
      errno: EEXIST,
      code: 'EEXIST',
    });
  }
}

function* copyFile(srcStat, src, dest, opts) {
  yield ['copyFile', src, dest, opts.mode];
  if (opts.preserveTimestamps) {
    // The file must be writable for utimes on some systems.
    if ((srcStat.mode & 0o200) === 0) yield ['chmod', dest, srcStat.mode | 0o200];
    yield* setDestTimestamps(src, dest);
  }
  yield ['chmod', dest, srcStat.mode];
}

function* setDestTimestamps(src, dest) {
  // src's atime changed when it was read, so stat it again.
  const updated = yield ['stat', src];
  yield ['utimes', dest, updated.atime, updated.mtime];
}

function* onDir(srcStat, destStat, src, dest, opts, path) {
  if (!destStat) {
    yield ['mkdir', dest];
    yield* copyDir(src, dest, opts, path);
    if (opts.preserveTimestamps) yield* setDestTimestamps(src, dest);
    yield ['chmod', dest, srcStat.mode];
    return;
  }
  if (opts.errorOnExist && !opts.force) {
    throw cpError('ERR_FS_CP_EEXIST', {
      message: `${dest} already exists`,
      path: dest,
      syscall: 'cp',
      errno: EEXIST,
      code: 'EEXIST',
    });
  }
  yield* copyDir(src, dest, opts, path);
  if (opts.preserveTimestamps) yield* setDestTimestamps(src, dest);
}

function* copyDir(src, dest, opts, path) {
  for (const name of yield ['readdir', src]) {
    const srcItem = path.join(src, name);
    const destItem = path.join(dest, name);
    const { destStat, skipped } = yield* checkPaths(srcItem, destItem, opts, path);
    if (!skipped) yield* getStatsForCopy(destStat, srcItem, destItem, opts, path);
  }
}

// Links are copied as links; a relative target is made absolute unless verbatimSymlinks.
function* onLink(destStat, src, dest, opts, path) {
  let resolvedSrc = yield ['readlink', src];
  if (!opts.verbatimSymlinks && !path.isAbsolute(resolvedSrc)) {
    resolvedSrc = path.resolve(path.dirname(src), resolvedSrc);
  }
  const srcIsDir = Boolean((yield ['statOrNull', src])?.isDirectory());
  const symlinkType = srcIsDir ? 'dir' : 'file';
  if (!destStat) return yield ['symlink', resolvedSrc, dest, symlinkType];
  let resolvedDest;
  try {
    resolvedDest = yield ['readlink', dest];
  } catch (err) {
    // dest is a file or directory; symlink fails if it exists.
    if (err.code === 'EINVAL') return yield ['symlink', resolvedSrc, dest, symlinkType];
    throw err;
  }
  if (!path.isAbsolute(resolvedDest)) resolvedDest = path.resolve(path.dirname(dest), resolvedDest);
  if (srcIsDir && isSrcSubdir(resolvedSrc, resolvedDest, path)) {
    throw cpError('ERR_FS_CP_EINVAL', {
      message: `cannot copy ${resolvedSrc} to a subdirectory of self ${resolvedDest}`,
      path: dest,
      syscall: 'cp',
      errno: EINVAL,
      code: 'EINVAL',
    });
  }
  // Unlinking dest would remove src's contents when src is under dest.
  const srcStat = yield ['stat', src];
  if (srcStat.isDirectory() && isSrcSubdir(resolvedDest, resolvedSrc, path)) {
    throw cpError('ERR_FS_CP_SYMLINK_TO_SUBDIRECTORY', {
      message: `cannot overwrite ${resolvedDest} with ${resolvedSrc}`,
      path: dest,
      syscall: 'cp',
      errno: EINVAL,
      code: 'EINVAL',
    });
  }
  yield ['unlink', dest];
  yield ['symlink', resolvedSrc, dest, symlinkType];
}

// --- Drivers -----------------------------------------------------------------------------------

// cpSync's calls, made in turn (internal/fs/utils.js driveSync). A filter returning a promise is
// an error here, as in Node.
function runSync(gen, fns) {
  return driveSync(gen, fns, (name, result) => {
    if (name === 'filter' && isPromise(result)) throw new ERR_INVALID_RETURN_VALUE('boolean', 'filter', result);
  });
}

// cp's calls, each awaited.
const runAsync = driveAsync;

module.exports = { cpFn, validateCpOptions, runSync, runAsync };
