// Copyright Joyent, Inc. and other Node contributors.
//
// Permission is hereby granted, free of charge, to any person obtaining a
// copy of this software and associated documentation files (the
// "Software"), to deal in the Software without restriction, including
// without limitation the rights to use, copy, modify, merge, publish,
// distribute, sublicense, and/or sell copies of the Software, and to permit
// persons to whom the Software is furnished to do so, subject to the
// following conditions:
//
// The above copyright notice and this permission notice shall be included
// in all copies or substantial portions of the Software.
//
// THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS
// OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF
// MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN
// NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM,
// DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR
// OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE
// USE OR OTHER DEALINGS IN THE SOFTWARE.

'use strict';

// node:child_process, adapted from Node v24.22.3 lib/child_process.js and the ChildProcess,
// getValidStdio and spawnSync parts of lib/internal/child_process.js. Changes: the libuv Process
// handle is the child ops of src/ops/child.rs (childSpawn, childWait, childKill, childRef,
// childSpawnSync); the stdio pipes are internal/stream_rid.js streams rather than net.Sockets;
// no IPC channel, so no fork() or 'ipc' stdio; a stdio slot is 'pipe', 'overlapped', 'inherit',
// 'ignore', or the parent's fd 0, 1 or 2 (or a stream with that `fd`); no diagnostics channels,
// debuglog or permission model.

const { ops } = internal;
const EventEmitter = require('events');
const { Buffer } = require('buffer');
const { promisify } = require('util');
const { isArrayBufferView } = require('util/types');
const { codes, errnoException, AbortError } = require('internal/errors');
const { getValidatedPath } = require('internal/fs/utils');
const {
  validateAbortSignal,
  validateArray,
  validateBoolean,
  validateFunction,
  validateObject,
  validateOneOf,
  validateString,
} = require('internal/validators');
const { readableFromRid, writableFromRid } = require('internal/stream_rid');
const { Readable } = require('stream');

const {
  ERR_CHILD_PROCESS_STDIO_MAXBUFFER,
  ERR_INVALID_ARG_TYPE,
  ERR_INVALID_ARG_VALUE,
  ERR_OUT_OF_RANGE,
  ERR_UNKNOWN_SIGNAL,
} = codes;

const MAX_BUFFER = 1024 * 1024;
const kEmptyObject = Object.freeze({ __proto__: null });

// --- Signals (internal/util convertToValidSignal) -------------------------------------------

const signals = ops.childSignals();
const signalNames = { __proto__: null };
for (const [name, number] of Object.entries(signals)) signalNames[number] ??= name;

function convertToValidSignal(signal) {
  if (typeof signal === 'number' && signalNames[signal] !== undefined) return signal;
  if (typeof signal === 'string') {
    const number = signals[signal.toUpperCase()];
    if (number !== undefined) return number;
  }
  throw new ERR_UNKNOWN_SIGNAL(signal);
}

// --- Helpers --------------------------------------------------------------------------------

function genericNodeError(message, properties) {
  const err = new Error(message);
  Object.assign(err, properties);
  return err;
}

function isInt32(value) {
  return value === (value | 0);
}

function validateArgumentNullCheck(arg, propName) {
  if (typeof arg === 'string' && arg.includes('\u0000')) {
    throw new ERR_INVALID_ARG_VALUE(propName, arg, 'must be a string without null bytes');
  }
}

function validateArgumentsNullCheck(args, propName) {
  for (let i = 0; i < args.length; ++i) validateArgumentNullCheck(args[i], `${propName}[${i}]`);
}

function validateTimeout(timeout) {
  if (timeout != null && !(Number.isInteger(timeout) && timeout >= 0)) {
    throw new ERR_OUT_OF_RANGE('timeout', 'an unsigned integer', timeout);
  }
}

function validateMaxBuffer(maxBuffer) {
  if (maxBuffer != null && !(typeof maxBuffer === 'number' && maxBuffer >= 0)) {
    throw new ERR_OUT_OF_RANGE('options.maxBuffer', 'a positive number', maxBuffer);
  }
}

function sanitizeKillSignal(killSignal) {
  if (typeof killSignal === 'string' || typeof killSignal === 'number') {
    return convertToValidSignal(killSignal);
  } else if (killSignal != null) {
    throw new ERR_INVALID_ARG_TYPE('options.killSignal', ['string', 'number'], killSignal);
  }
}

// --- stdio ------------------------------------------------------------------------------------

function stdioStringToArray(stdio) {
  switch (stdio) {
    case 'ignore':
    case 'overlapped':
    case 'pipe':
      return [stdio, stdio, stdio];
    case 'inherit':
      return [0, 1, 2];
    default:
      throw new ERR_INVALID_ARG_VALUE('stdio', stdio);
  }
}

// What each stdio slot is, as the child ops take it: 'pipe', 'inherit', 'ignore' or a parent fd.
function getValidStdio(stdio) {
  if (typeof stdio === 'string') {
    stdio = stdioStringToArray(stdio);
  } else if (!Array.isArray(stdio)) {
    throw new ERR_INVALID_ARG_VALUE('stdio', stdio);
  }
  const slots = [];
  for (let i = 0; i < Math.max(3, stdio.length); i++) {
    let slot = stdio[i] ?? (i < 3 ? 'pipe' : 'ignore');
    if (slot === 'overlapped' || (typeof slot === 'number' && slot < 0)) slot = 'pipe';
    if (slot === 'inherit' && i < 3) slot = i;
    if (slot !== null && typeof slot === 'object' && typeof slot.fd === 'number') slot = slot.fd;
    if (i >= 3) {
      if (slot !== 'ignore') throw new ERR_INVALID_ARG_VALUE(`stdio[${i}]`, stdio[i], 'is not supported by Rustron');
      continue;
    }
    if (slot === 'pipe' || slot === 'ignore') {
      slots.push(slot);
    } else if (typeof slot === 'number' && Number.isInteger(slot) && slot >= 0 && slot <= 2) {
      slots.push(slot === i ? 'inherit' : slot);
    } else if (slot === 'ipc') {
      throw new ERR_INVALID_ARG_VALUE('stdio', stdio, 'cannot have an IPC channel in Rustron');
    } else {
      throw new ERR_INVALID_ARG_VALUE('stdio', stdio);
    }
  }
  return slots;
}

// --- ChildProcess -----------------------------------------------------------------------------

// Errors that are emitted as 'error' rather than thrown (libuv's run-time spawn errors).
const kRuntimeSpawnErrors = new Set(['EACCES', 'EAGAIN', 'EMFILE', 'ENFILE', 'ENOENT']);

function ChildProcess() {
  EventEmitter.call(this);

  this._closesNeeded = 1;
  this._closesGot = 0;
  this.connected = false;

  this.signalCode = null;
  this.exitCode = null;
  this.killed = false;
  this.spawnfile = null;

  this._handle = new Process(this);
}
Object.setPrototypeOf(ChildProcess.prototype, EventEmitter.prototype);
Object.setPrototypeOf(ChildProcess, EventEmitter);

// The child's native side, as Node's Process handle: rid of the running child, or null.
class Process {
  constructor(owner) {
    this.owner = owner;
    this.rid = null;
    this.pid = undefined;
    // `exitCode` is a negative errno when the spawn failed; `raw` is then the op error.
    this.onexit = (exitCode, signalCode, raw) => onexit(owner, exitCode, signalCode, raw);
  }

  close() {
    this.rid = null;
  }

  kill(signal) {
    if (this.rid === null) return { code: 'ESRCH' };
    try {
      ops.childKill(this.rid, signal);
      return null;
    } catch (err) {
      return err;
    }
  }

  ref() {
    if (this.rid !== null) ops.childRef(this.rid, true);
  }

  unref() {
    if (this.rid !== null) ops.childRef(this.rid, false);
  }
}

function onexit(subprocess, exitCode, signalCode, raw) {
  if (signalCode) {
    subprocess.signalCode = signalCode;
  } else {
    subprocess.exitCode = exitCode;
  }

  if (subprocess.stdin) subprocess.stdin.destroy();

  subprocess._handle.close();
  subprocess._handle = null;

  if (exitCode < 0) {
    const syscall = subprocess.spawnfile ? 'spawn ' + subprocess.spawnfile : 'spawn';
    const err = errnoException(raw, syscall);
    if (subprocess.spawnfile) err.path = subprocess.spawnfile;
    err.spawnargs = subprocess.spawnargs.slice(1);
    subprocess.emit('error', err);
  } else {
    subprocess.emit('exit', subprocess.exitCode, subprocess.signalCode);
  }

  // If any of the stdio streams have not been touched, pull all the data through so that it
  // can get the EOF and emit a 'close' event, on nextTick so that the user has one last chance
  // to consume the output.
  process.nextTick(flushStdio, subprocess);

  maybeClose(subprocess);
}

function flushStdio(subprocess) {
  const stdio = subprocess.stdio;
  if (stdio == null) return;
  for (let i = 0; i < stdio.length; i++) {
    const stream = stdio[i];
    if (!stream || !stream.readable) continue;
    stream.resume();
  }
}

function maybeClose(subprocess) {
  subprocess._closesGot++;
  if (subprocess._closesGot === subprocess._closesNeeded) {
    subprocess.emit('close', subprocess.exitCode, subprocess.signalCode);
  }
}

function onErrorNT(self, raw) {
  self._handle.onexit(raw.errno, null, raw);
}

function onSpawnNT(self) {
  self.emit('spawn');
}

ChildProcess.prototype.spawn = function spawn(options) {
  validateObject(options, 'options');

  const stdio = getValidStdio(options.stdio || 'pipe');
  options.stdio = stdio;

  validateOneOf(options.serialization, 'options.serialization', [undefined, 'json', 'advanced']);

  validateString(options.file, 'options.file');
  this.spawnfile = options.file;

  if (options.args === undefined) {
    this.spawnargs = [];
  } else {
    validateArray(options.args, 'options.args');
    this.spawnargs = options.args;
  }

  // Node's C++ converts each argument with ToString, once.
  const args = this.spawnargs.map(String);
  let spawned = null;
  let failed = null;
  try {
    spawned = ops.childSpawn({
      file: options.file,
      args,
      cwd: options.cwd,
      env: options.envPairs,
      stdio,
      detached: !!options.detached,
      windowsHide: !!options.windowsHide,
      windowsVerbatimArguments: !!options.windowsVerbatimArguments,
      uid: options.uid,
      gid: options.gid,
    });
  } catch (err) {
    if (typeof err.code !== 'string' || typeof err.errno !== 'number') throw err;
    failed = err;
  }

  if (failed !== null) {
    if (!kRuntimeSpawnErrors.has(failed.code)) {
      this._handle.close();
      this._handle = null;
      throw errnoException(failed, 'spawn');
    }
    // Run-time errors are emitted, not thrown.
    process.nextTick(onErrorNT, this, failed);
    if (failed.code === 'EMFILE' || failed.code === 'ENFILE') return failed.errno;
  } else {
    this._handle.rid = spawned.rid;
    this._handle.pid = spawned.pid;
    process.nextTick(onSpawnNT, this);
    ops.childWait(spawned.rid).then(({ code, signal }) => {
      if (this._handle !== null) this._handle.onexit(code, signal);
    });
  }

  this.pid = this._handle.pid;

  const rids = spawned === null ? [] : [spawned.stdin, spawned.stdout, spawned.stderr];
  const streams = stdio.map((slot, i) => {
    if (slot !== 'pipe') return null;
    let stream;
    if (rids[i] !== undefined) {
      stream = i === 0 ? writableFromRid(rids[i]) : readableFromRid(rids[i]);
    } else if (i === 0) {
      // The spawn failed: a stdin that was never connected.
      stream = writableFromRid(-1);
    } else {
      stream = new Readable({ read() { this.push(null); } });
    }
    if (i > 0) {
      this._closesNeeded++;
      stream.on('close', () => maybeClose(this));
    }
    return stream;
  });

  this.stdin = streams[0];
  this.stdout = streams[1];
  this.stderr = streams[2];
  this.stdio = streams;

  return failed === null ? 0 : failed.errno;
};

ChildProcess.prototype.kill = function kill(sig) {
  const signal = sig === 0 ? sig : convertToValidSignal(sig === undefined ? 'SIGTERM' : sig);

  if (this._handle) {
    const err = this._handle.kill(signal);
    if (err === null) {
      this.killed = true;
      return true;
    }
    if (err.code === 'ESRCH' || err.code === 'EBADF') {
      // Already dead (EBADF: reaped, its rid closed, and 'exit' not yet emitted).
    } else if (err.code === 'EINVAL' || err.code === 'ENOSYS') {
      // The platform doesn't support this signal.
      throw errnoException(err, 'kill');
    } else {
      // Other error, almost certainly EPERM.
      this.emit('error', errnoException(err, 'kill'));
    }
  }

  return false;
};

ChildProcess.prototype[Symbol.dispose] = function () {
  if (!this.killed) this.kill();
};

ChildProcess.prototype.ref = function ref() {
  if (this._handle) this._handle.ref();
};

ChildProcess.prototype.unref = function unref() {
  if (this._handle) this._handle.unref();
};

// --- normalizeSpawnArguments ------------------------------------------------------------------

let emittedDEP0190Already = false;

function normalizeSpawnArguments(file, args, options) {
  validateString(file, 'file');
  validateArgumentNullCheck(file, 'file');

  if (file.length === 0) throw new ERR_INVALID_ARG_VALUE('file', file, 'cannot be empty');

  if (Array.isArray(args)) {
    args = args.slice();
  } else if (args == null) {
    args = [];
  } else if (typeof args !== 'object') {
    throw new ERR_INVALID_ARG_TYPE('args', 'object', args);
  } else {
    options = args;
    args = [];
  }

  validateArgumentsNullCheck(args, 'args');

  if (options === undefined) options = kEmptyObject;
  else validateObject(options, 'options');

  options = { __proto__: null, ...options };
  let cwd = options.cwd;

  if (cwd != null) cwd = getValidatedPath(cwd, 'options.cwd');
  if (typeof cwd !== 'string' && cwd != null) cwd = Buffer.from(cwd).toString();

  if (options.detached != null) validateBoolean(options.detached, 'options.detached');

  if (options.uid != null && !isInt32(options.uid)) {
    throw new ERR_INVALID_ARG_TYPE('options.uid', 'int32', options.uid);
  }

  if (options.gid != null && !isInt32(options.gid)) {
    throw new ERR_INVALID_ARG_TYPE('options.gid', 'int32', options.gid);
  }

  if (options.shell != null && typeof options.shell !== 'boolean' && typeof options.shell !== 'string') {
    throw new ERR_INVALID_ARG_TYPE('options.shell', ['boolean', 'string'], options.shell);
  }

  if (options.argv0 != null) {
    validateString(options.argv0, 'options.argv0');
    validateArgumentNullCheck(options.argv0, 'options.argv0');
  }

  if (options.windowsHide != null) validateBoolean(options.windowsHide, 'options.windowsHide');

  let { windowsVerbatimArguments } = options;
  if (windowsVerbatimArguments != null) {
    validateBoolean(windowsVerbatimArguments, 'options.windowsVerbatimArguments');
  }

  if (options.shell) {
    validateArgumentNullCheck(options.shell, 'options.shell');
    if (args.length > 0 && !emittedDEP0190Already) {
      process.emitWarning(
        'Passing args to a child process with shell option true can lead to security ' +
          'vulnerabilities, as the arguments are not escaped, only concatenated.',
        'DeprecationWarning',
        'DEP0190',
      );
      emittedDEP0190Already = true;
    }

    const command = args.length > 0 ? `${file} ${args.join(' ')}` : file;
    // Set the shell, switches, and commands.
    if (process.platform === 'win32') {
      if (typeof options.shell === 'string') file = options.shell;
      else file = process.env.comspec || 'cmd.exe';
      // '/d /s /c' is used only for cmd.exe.
      if (/^(?:.*\\)?cmd(?:\.exe)?$/i.exec(file) !== null) {
        args = ['/d', '/s', '/c', `"${command}"`];
        windowsVerbatimArguments = true;
      } else {
        args = ['-c', command];
      }
    } else {
      if (typeof options.shell === 'string') file = options.shell;
      else if (process.platform === 'android') file = '/system/bin/sh';
      else file = '/bin/sh';
      args = ['-c', command];
    }
  }

  if (typeof options.argv0 === 'string') {
    args.unshift(options.argv0);
  } else {
    args.unshift(file);
  }

  // Shallow copy to guarantee changes won't impact process.env.
  const env = options.env || { ...process.env };
  const envPairs = [];

  // process.env.NODE_V8_COVERAGE always propagates.
  if (process.env.NODE_V8_COVERAGE !== undefined && options.env && options.env.NODE_V8_COVERAGE === undefined) {
    env.NODE_V8_COVERAGE = process.env.NODE_V8_COVERAGE;
  }

  let envKeys = [];
  // Prototype values are intentionally included.
  for (const key in env) envKeys.push(key);

  if (process.platform === 'win32') {
    // On Windows env keys are case insensitive. Filter out duplicates, keeping only the first
    // one (in lexicographic order).
    const sawKey = new Set();
    envKeys = envKeys.sort().filter((key) => {
      const uppercaseKey = key.toUpperCase();
      if (sawKey.has(uppercaseKey)) return false;
      sawKey.add(uppercaseKey);
      return true;
    });
  }

  for (const key of envKeys) {
    const value = env[key];
    if (value !== undefined) {
      validateArgumentNullCheck(key, `options.env['${key}']`);
      validateArgumentNullCheck(value, `options.env['${key}']`);
      envPairs.push(`${key}=${value}`);
    }
  }

  return {
    __proto__: null,
    ...options,
    args,
    cwd,
    detached: !!options.detached,
    envPairs,
    file,
    windowsHide: !!options.windowsHide,
    windowsVerbatimArguments: !!windowsVerbatimArguments,
  };
}

// --- spawn, exec, execFile --------------------------------------------------------------------

function abortChildProcess(child, killSignal, reason) {
  if (!child) return;
  try {
    if (child.kill(killSignal)) {
      child.emit('error', new AbortError(undefined, { cause: reason }));
    }
  } catch (err) {
    child.emit('error', err);
  }
}

function spawn(file, args, options) {
  options = normalizeSpawnArguments(file, args, options);
  validateTimeout(options.timeout);
  validateAbortSignal(options.signal, 'options.signal');
  const killSignal = sanitizeKillSignal(options.killSignal);
  const child = new ChildProcess();

  child.spawn(options);

  if (options.timeout > 0) {
    let timeoutId = setTimeout(() => {
      if (timeoutId) {
        try {
          child.kill(killSignal);
        } catch (err) {
          child.emit('error', err);
        }
        timeoutId = null;
      }
    }, options.timeout);

    // 'close' always fires after 'exit', or after 'error' on a spawn failure.
    child.once('close', () => {
      if (timeoutId) {
        clearTimeout(timeoutId);
        timeoutId = null;
      }
    });
  }

  if (options.signal) {
    const signal = options.signal;
    const onAbortListener = () => abortChildProcess(child, killSignal, options.signal.reason);
    if (signal.aborted) {
      process.nextTick(onAbortListener);
    } else {
      signal.addEventListener('abort', onAbortListener, { once: true });
      child.once('exit', () => signal.removeEventListener('abort', onAbortListener));
    }
  }

  return child;
}

function normalizeExecArgs(command, options, callback) {
  validateString(command, 'command');
  validateArgumentNullCheck(command, 'command');

  if (typeof options === 'function') {
    callback = options;
    options = undefined;
  }

  // Make a shallow copy so we don't clobber the user's options object.
  options = { __proto__: null, ...options };
  options.shell = typeof options.shell === 'string' ? options.shell : true;

  return { file: command, options, callback };
}

function exec(command, options, callback) {
  const opts = normalizeExecArgs(command, options, callback);
  return module.exports.execFile(opts.file, opts.options, opts.callback);
}

function customPromiseExecFunction(orig) {
  const fn = {
    [orig.name](...args) {
      let resolve;
      let reject;
      const promise = new Promise((res, rej) => {
        resolve = res;
        reject = rej;
      });

      promise.child = orig(...args, (err, stdout, stderr) => {
        if (err !== null) {
          err.stdout = stdout;
          err.stderr = stderr;
          reject(err);
        } else {
          resolve({ stdout, stderr });
        }
      });

      return promise;
    },
  }[orig.name];
  return fn;
}

Object.defineProperty(exec, promisify.custom, {
  __proto__: null,
  enumerable: false,
  value: customPromiseExecFunction(exec),
});

function normalizeExecFileArgs(file, args, options, callback) {
  if (Array.isArray(args)) {
    args = args.slice();
  } else if (args != null && typeof args === 'object') {
    callback = options;
    options = args;
    args = null;
  } else if (typeof args === 'function') {
    callback = args;
    options = null;
    args = null;
  }

  args ??= [];

  if (typeof options === 'function') {
    callback = options;
  } else if (options != null) {
    validateObject(options, 'options');
  }

  options ??= kEmptyObject;

  if (callback != null) validateFunction(callback, 'callback');

  if (options.argv0 != null) {
    validateString(options.argv0, 'options.argv0');
    validateArgumentNullCheck(options.argv0, 'options.argv0');
  }

  return { file, args, options, callback };
}

function execFile(file, args, options, callback) {
  ({ file, args, options, callback } = normalizeExecFileArgs(file, args, options, callback));

  options = {
    __proto__: null,
    encoding: 'utf8',
    timeout: 0,
    maxBuffer: MAX_BUFFER,
    killSignal: 'SIGTERM',
    cwd: null,
    env: null,
    shell: false,
    ...options,
  };

  validateTimeout(options.timeout);
  validateMaxBuffer(options.maxBuffer);
  options.killSignal = sanitizeKillSignal(options.killSignal);

  const child = spawn(file, args, {
    cwd: options.cwd,
    env: options.env,
    gid: options.gid,
    shell: options.shell,
    signal: options.signal,
    uid: options.uid,
    windowsHide: !!options.windowsHide,
    windowsVerbatimArguments: !!options.windowsVerbatimArguments,
  });

  let encoding;
  const _stdout = [];
  const _stderr = [];
  if (options.encoding !== 'buffer' && Buffer.isEncoding(options.encoding)) {
    encoding = options.encoding;
  } else {
    encoding = null;
  }
  let stdoutLen = 0;
  let stderrLen = 0;
  let killed = false;
  let exited = false;
  let timeoutId;

  let ex = null;

  let cmd = file;

  function exithandler(code, signal) {
    if (exited) return;
    exited = true;

    if (timeoutId) {
      clearTimeout(timeoutId);
      timeoutId = null;
    }

    if (!callback) return;

    // Merge chunks.
    let stdout;
    let stderr;
    if (encoding || child.stdout?.readableEncoding) {
      stdout = _stdout.join('');
    } else {
      stdout = Buffer.concat(_stdout);
    }
    if (encoding || child.stderr?.readableEncoding) {
      stderr = _stderr.join('');
    } else {
      stderr = Buffer.concat(_stderr);
    }

    if (!ex && code === 0 && signal === null) {
      callback(null, stdout, stderr);
      return;
    }

    if (args?.length) cmd += ` ${args.join(' ')}`;

    ex ||= genericNodeError(`Command failed: ${cmd}\n${stderr}`, {
      code,
      killed: child.killed || killed,
      signal,
    });

    ex.cmd = cmd;
    callback(ex, stdout, stderr);
  }

  function errorhandler(e) {
    ex = e;
    if (child.stdout) child.stdout.destroy();
    if (child.stderr) child.stderr.destroy();
    exithandler();
  }

  function kill() {
    if (child.stdout) child.stdout.destroy();
    if (child.stderr) child.stderr.destroy();

    killed = true;
    try {
      child.kill(options.killSignal);
    } catch (e) {
      ex = e;
      exithandler();
    }
  }

  if (options.timeout > 0) {
    timeoutId = setTimeout(function delayedKill() {
      kill();
      timeoutId = null;
    }, options.timeout);
  }

  function collector(stream, chunks, name) {
    let length = 0;
    if (encoding) stream.setEncoding(encoding);
    stream.on('data', function onChildData(chunk) {
      // Do not need to count the length.
      if (options.maxBuffer === Infinity) {
        chunks.push(chunk);
        return;
      }
      const streamEncoding = stream.readableEncoding;
      const chunkLength = streamEncoding ? Buffer.byteLength(chunk, streamEncoding) : chunk.length;
      length += chunkLength;

      if (length > options.maxBuffer) {
        const truncatedLen = options.maxBuffer - (length - chunkLength);
        chunks.push(chunk.slice(0, truncatedLen));
        ex = new ERR_CHILD_PROCESS_STDIO_MAXBUFFER(name);
        kill();
      } else {
        chunks.push(chunk);
      }
    });
  }

  if (child.stdout) collector(child.stdout, _stdout, 'stdout');
  if (child.stderr) collector(child.stderr, _stderr, 'stderr');

  child.addListener('close', exithandler);
  child.addListener('error', errorhandler);

  return child;
}

Object.defineProperty(execFile, promisify.custom, {
  __proto__: null,
  enumerable: false,
  value: customPromiseExecFunction(execFile),
});

// --- Sync -------------------------------------------------------------------------------------

function spawnSync(file, args, options) {
  options = {
    __proto__: null,
    maxBuffer: MAX_BUFFER,
    ...normalizeSpawnArguments(file, args, options),
  };

  validateTimeout(options.timeout);
  validateMaxBuffer(options.maxBuffer);
  options.killSignal = sanitizeKillSignal(options.killSignal);

  const stdio = getValidStdio(options.stdio || 'pipe');

  let input = options.input;
  if (input != null && !isArrayBufferView(input) && typeof input !== 'string') {
    throw new ERR_INVALID_ARG_TYPE('options.stdio[0]', ['Buffer', 'TypedArray', 'DataView', 'string'], input);
  }
  if (typeof input === 'string') input = Buffer.from(input, options.encoding);
  if (!input) input = undefined;

  const ret = ops.childSpawnSync({
    file: options.file,
    // Node's C++ converts each argument with ToString, once.
    args: options.args.map(String),
    cwd: options.cwd,
    env: options.envPairs,
    stdio,
    detached: options.detached,
    windowsHide: options.windowsHide,
    windowsVerbatimArguments: options.windowsVerbatimArguments,
    uid: options.uid,
    gid: options.gid,
    input,
    timeout: options.timeout,
    killSignal: options.killSignal,
    maxBuffer: options.maxBuffer === Infinity ? undefined : options.maxBuffer,
  });

  // Node's property order: error, status, signal, output, pid, stdout, stderr.
  const result = {};
  if (ret.error) result.error = ret.error;
  result.status = ret.status;
  result.signal = ret.signal;
  // Output is null when the child could not start.
  const spawned = !(ret.error && ret.pid === 0);
  result.output = spawned
    ? [null, ret.stdout === null ? null : toBuffer(ret.stdout), ret.stderr === null ? null : toBuffer(ret.stderr)]
    : null;
  result.pid = ret.pid;

  if (result.output && options.encoding && options.encoding !== 'buffer') {
    for (let i = 0; i < result.output.length; i++) {
      if (!result.output[i]) continue;
      result.output[i] = result.output[i].toString(options.encoding);
    }
  }

  result.stdout = result.output?.[1];
  result.stderr = result.output?.[2];

  if (result.error) {
    result.error = errnoException(result.error, 'spawnSync ' + options.file);
    result.error.path = options.file;
    result.error.spawnargs = options.args.slice(1);
  }

  return result;
}

function toBuffer(bytes) {
  return Buffer.from(bytes.buffer, bytes.byteOffset, bytes.byteLength);
}

function checkExecSyncError(ret, args, cmd) {
  let err;
  if (ret.error) {
    err = ret.error;
    Object.assign(err, ret);
  } else if (ret.status !== 0) {
    let msg = 'Command failed: ';
    msg += cmd || args.join(' ');
    if (ret.stderr && ret.stderr.length > 0) msg += `\n${ret.stderr.toString()}`;
    err = genericNodeError(msg, ret);
  }
  return err;
}

function execFileSync(file, args, options) {
  ({ file, args, options } = normalizeExecFileArgs(file, args, options));

  const inheritStderr = !options.stdio;
  const ret = spawnSync(file, args, options);

  if (inheritStderr && ret.stderr) process.stderr.write(ret.stderr);

  const errArgs = [options.argv0 || file, ...args];
  const err = checkExecSyncError(ret, errArgs);

  if (err) throw err;

  return ret.stdout;
}

function execSync(command, options) {
  const opts = normalizeExecArgs(command, options, null);
  const inheritStderr = !opts.options.stdio;

  const ret = spawnSync(opts.file, opts.options);

  if (inheritStderr && ret.stderr) process.stderr.write(ret.stderr);

  const err = checkExecSyncError(ret, undefined, command);

  if (err) throw err;

  return ret.stdout;
}

function fork() {
  throw new codes.ERR_METHOD_NOT_IMPLEMENTED('fork()');
}

module.exports = {
  ChildProcess,
  exec,
  execFile,
  execFileSync,
  execSync,
  fork,
  spawn,
  spawnSync,
};
