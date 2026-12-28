'use strict';

// node:fs/promises (also fs.promises): the promise form of each call in internal/fs/utils.js
// `calls`, run on the blocking pool, plus FileHandle, which `open` resolves to.

const EventEmitter = require('events');
const utils = require('internal/fs/utils');
const cp = require('internal/fs/cp');
const { validateObject, kValidateObjectAllowNullable } = require('internal/validators');

const { calls, callAsync, constants, getValidatedFd, getValidatedPath, readArgs, writeArgs, copyInto, lazy, statsFrom } =
  utils;

const promises = module.exports;

function define(name, spec) {
  promises[name] = {
    async [name](...args) {
      return utils.runAsync(spec, args.slice(0, spec.arity));
    },
  }[name];
}

for (const name of Object.keys(calls)) {
  if (!['realpath', 'realpathNative', 'readdirPromises', 'close'].includes(name) && !name.startsWith('f')) {
    define(name, calls[name]);
  }
}
// fs.promises.realpath is the OS's realpath, and readdir does not follow links, as in Node.
define('realpath', calls.realpathNative);
define('readdir', calls.readdirPromises);

// readFile, writeFile and appendFile also take a FileHandle.
for (const name of ['readFile', 'writeFile', 'appendFile']) {
  const plain = promises[name];
  promises[name] = {
    async [name](path, ...rest) {
      if (path instanceof FileHandle) return path[name](...rest);
      return plain(path, ...rest);
    },
  }[name];
}

promises.open = async function open(path, flags, mode) {
  return new FileHandle(await utils.runAsync(calls.open, [path, flags, mode]));
};

promises.cp = async function cp_(src, dest, options) {
  const opts = cp.validateCpOptions(options);
  src = getValidatedPath(src, 'src');
  dest = getValidatedPath(dest, 'dest');
  const statOrNull = (stat) => (path) =>
    stat(path).then(undefined, (err) => {
      if (err.code === 'ENOENT') return null;
      throw err;
    });
  return cp.runAsync(cp.cpFn(src, dest, opts, lazy.path), {
    filter: (s, d) => opts.filter(s, d),
    stat: promises.stat,
    lstat: promises.lstat,
    statOrNull: statOrNull(promises.stat),
    lstatOrNull: statOrNull(promises.lstat),
    mkdir: promises.mkdir,
    readdir: promises.readdir,
    copyFile: promises.copyFile,
    chmod: promises.chmod,
    utimes: promises.utimes,
    readlink: promises.readlink,
    symlink: promises.symlink,
    unlink: promises.unlink,
  });
};
Object.defineProperty(promises.cp, 'name', { value: 'cp' });

promises.constants = constants;

// --- FileHandle --------------------------------------------------------------------------------

const kFd = Symbol('kFd');
const kClosing = Symbol('kClosing');

class FileHandle extends EventEmitter {
  constructor(fd) {
    super();
    this[kFd] = fd;
    this[kClosing] = undefined;
  }

  get fd() {
    return this[kFd];
  }

  #checkOpen(syscall) {
    if (this[kFd] === -1) {
      const err = new Error('file closed');
      err.code = 'EBADF';
      err.syscall = syscall;
      throw err;
    }
    return this[kFd];
  }

  // read(buffer, offset?, length?, position?), read(buffer, options?) or read(options?):
  // { bytesRead, buffer }.
  async read(bufferOrOptions, offset, length, position) {
    const fd = this.#checkOpen('read');
    let buffer = bufferOrOptions;
    if (!ArrayBuffer.isView(buffer)) {
      if (bufferOrOptions !== undefined) validateObject(bufferOrOptions, 'options', kValidateObjectAllowNullable);
      ({ buffer = lazy.Buffer.alloc(16384), offset = 0, length = buffer.byteLength - offset, position = null } =
        bufferOrOptions ?? {});
    }
    const a = readArgs(fd, buffer, offset, length, position);
    if (a.empty) return { __proto__: null, bytesRead: 0, buffer };
    const bytes = await callAsync('fsRead', fd, a.length, a.position);
    return { __proto__: null, bytesRead: copyInto(buffer, a.offset, bytes), buffer };
  }

  // write(buffer, offset?, length?, position?), write(buffer, options?) or
  // write(string, position?, encoding?): { bytesWritten, buffer }.
  async write(data, offsetOrOptions, length, position) {
    const fd = this.#checkOpen('write');
    if (data?.byteLength === 0) return { __proto__: null, bytesWritten: 0, buffer: data };
    const a = writeArgs(fd, data, offsetOrOptions, length, position);
    const bytesWritten = await callAsync('fsWrite', fd, a.bytes, a.position);
    return { __proto__: null, bytesWritten, buffer: data };
  }

  async stat(options) {
    utils.checkStatOptions(options);
    return statsFrom(await callAsync('fsFstat', this.#checkOpen('fstat')));
  }

  async readFile(options) {
    const fd = this.#checkOpen('read');
    return utils.runAsync(calls.readFile, [fd, options]);
  }

  async writeFile(data, options) {
    return utils.runAsync(calls.writeFile, [this.#checkOpen('write'), data, options]);
  }

  async appendFile(data, options) {
    return utils.runAsync(calls.appendFile, [this.#checkOpen('write'), data, options]);
  }

  async truncate(len = 0) {
    return utils.runAsync(calls.ftruncate, [this.#checkOpen('ftruncate'), len]);
  }

  async chmod(mode) {
    return utils.runAsync(calls.fchmod, [this.#checkOpen('fchmod'), mode]);
  }

  async sync() {
    return utils.runAsync(calls.fsync, [this.#checkOpen('fsync')]);
  }

  async datasync() {
    return utils.runAsync(calls.fdatasync, [this.#checkOpen('fdatasync')]);
  }

  // Closing twice gives the first close's promise; a closed handle's fd is -1.
  close() {
    if (this[kFd] === -1) return Promise.resolve();
    if (this[kClosing]) return this[kClosing];
    const fd = getValidatedFd(this[kFd]);
    this[kClosing] = callAsync('fsClose', fd).then(
      () => {
        this[kFd] = -1;
        this[kClosing] = undefined;
        this.emit('close');
      },
      (err) => {
        this[kClosing] = undefined;
        throw err;
      },
    );
    return this[kClosing];
  }

  async [Symbol.asyncDispose]() {
    return this.close();
  }
}
