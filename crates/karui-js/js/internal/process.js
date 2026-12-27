'use strict';

// Node's `process`: identity, environment, exit, timing, stdout/stderr and warnings, on the ops in
// src/ops/process.rs. Also the parts of the event loop that run in JS, as in Node:
//
//   processTicksAndRejections()  - after each macrotask: process.nextTick callbacks, then promise
//                                   jobs (ops.runMicrotasks), until both are empty; then the
//                                   rejections nobody handled ('unhandledRejection');
//   triggerUncaughtException(err, fromPromise)
//                                 - an exception nothing caught: 'uncaughtException' listeners
//                                   handle it, or it is printed, 'exit' is emitted and the process
//                                   ends with code 1 (ops.terminate, which no JS can catch);
//   emitBeforeExit(), emitExit(unsettledMain)
//                                 - when the loop is empty; emitExit returns the exit code.
//
// `process` is an EventEmitter (node:events).

const { ops } = internal;
const { formatStack, fromOpError, invalidArgType, invalidArgInstance, outOfRange } = require('internal/errors');
const { inspect } = require('internal/util/inspect');
const EventEmitter = require('node/events');
const { normalizeEncoding, encodeString } = require('internal/web/text');

const info = ops.processInfo();

const NODE_VERSION = 'v24.22.3';
// Node's exit codes.
const kGenericUserError = 1;
const kExceptionInFatalExceptionHandler = 7;
const kUnsettledTopLevelAwait = 13;

// --- The process object ---------------------------------------------------------------------

// Named `process` so it shows as `[object process]`, as in Node.
const process = new (class process extends EventEmitter {})();
Object.defineProperty(process, Symbol.toStringTag, { value: 'process', configurable: true });

process.title = 'node';
process.version = NODE_VERSION;
process.versions = { node: NODE_VERSION.slice(1), karui: info.version };
process.arch = info.arch;
process.platform = info.platform;
process.pid = info.pid;
process.ppid = info.ppid;
process.execPath = info.execPath;
process.argv0 = info.argv0;
process.argv = [info.execPath, ...info.args];
process.execArgv = [];
process.env = makeEnv();
process._exiting = false;

let exitCode;

function validateExitCode(code) {
  if (code === undefined || code === null) return;
  if (typeof code === 'string' && code !== '' && Number.isInteger(+code)) return;
  if (typeof code !== 'number') throw invalidArgType('code', 'number', code);
  if (!Number.isInteger(code)) throw outOfRange('code', 'an integer', code);
}

Object.defineProperty(process, 'exitCode', {
  get() {
    return exitCode;
  },
  set(code) {
    validateExitCode(code);
    exitCode = code;
  },
  enumerable: true,
  configurable: false,
});

function exitCodeNumber(fallback = 0) {
  return exitCode === undefined || exitCode === null ? fallback : Number(exitCode) | 0;
}

// The live environment: reads and writes go to the OS (src/ops/process.rs), and values are
// stored as strings. Names not in the environment fall back to Object.prototype, as in Node.
function makeEnv() {
  const target = {};
  return new Proxy(target, {
    get(t, key, receiver) {
      if (typeof key === 'string') {
        const value = ops.envGet(key);
        if (value !== undefined) return value;
      }
      return Reflect.get(t, key, receiver);
    },
    set(t, key, value) {
      if (typeof key === 'symbol') throw new TypeError('Cannot convert a Symbol value to a string');
      ops.envSet(key, `${value}`);
      return true;
    },
    defineProperty(t, key, descriptor) {
      if (typeof key === 'symbol' || !('value' in descriptor)) {
        const err = new TypeError("'process.env' only accepts a configurable, writable, and enumerable data descriptor");
        err.code = 'ERR_INVALID_OBJECT_DEFINE_PROPERTY';
        throw err;
      }
      ops.envSet(key, `${descriptor.value}`);
      return true;
    },
    deleteProperty(t, key) {
      if (typeof key === 'string') ops.envDelete(key);
      return true;
    },
    has(t, key) {
      return (typeof key === 'string' && ops.envGet(key) !== undefined) || Reflect.has(t, key);
    },
    ownKeys() {
      return ops.envKeys();
    },
    getOwnPropertyDescriptor(t, key) {
      if (typeof key !== 'string') return undefined;
      const value = ops.envGet(key);
      if (value === undefined) return undefined;
      return { value, writable: true, enumerable: true, configurable: true };
    },
  });
}

process.cwd = function cwd() {
  try {
    return ops.processCwd();
  } catch (raw) {
    throw fromOpError(raw);
  }
};

process.chdir = function chdir(directory) {
  if (typeof directory !== 'string') throw invalidArgType('directory', 'string', directory);
  try {
    ops.processChdir(directory);
  } catch (raw) {
    throw fromOpError(raw);
  }
};

process.exit = function exit(code) {
  if (code !== undefined) process.exitCode = code;
  if (!process._exiting) {
    process._exiting = true;
    process.emit('exit', exitCodeNumber());
  }
  ops.terminate(exitCodeNumber());
};

const NS_PER_SEC = 1000000000n;

function hrtime(time) {
  const now = ops.processHrtime();
  let seconds = Number(now / NS_PER_SEC);
  let nanoseconds = Number(now % NS_PER_SEC);
  if (time !== undefined) {
    if (!Array.isArray(time)) throw invalidArgInstance('time', 'Array', time);
    if (time.length !== 2) throw outOfRange('time', '2', time.length);
    seconds -= time[0];
    nanoseconds -= time[1];
    if (nanoseconds < 0) {
      seconds -= 1;
      nanoseconds += 1e9;
    }
  }
  return [seconds, nanoseconds];
}
hrtime.bigint = function bigint() {
  return ops.processHrtime();
};
process.hrtime = hrtime;

process.uptime = function uptime() {
  return Number(ops.processHrtime()) / 1e9;
};

function memoryUsage() {
  const { heapTotal, heapUsed } = ops.heapStats();
  return { rss: ops.processRss(), heapTotal, heapUsed, external: 0, arrayBuffers: 0 };
}
memoryUsage.rss = function rss() {
  return ops.processRss();
};
process.memoryUsage = memoryUsage;

// --- process.nextTick and the checkpoint ----------------------------------------------------

const ticks = [];
let tickHead = 0;

process.nextTick = function nextTick(callback, ...args) {
  if (typeof callback !== 'function') throw invalidArgType('callback', 'function', callback);
  if (process._exiting) return;
  ticks.push({ callback, args });
};

function runTicks() {
  while (tickHead < ticks.length) {
    const tick = ticks[tickHead];
    ticks[tickHead++] = undefined;
    try {
      Reflect.apply(tick.callback, undefined, tick.args);
    } catch (err) {
      triggerUncaughtException(err, false);
    }
  }
  ticks.length = 0;
  tickHead = 0;
}

// Node's order: every queued tick (and the ticks they queue), then every promise job, again until
// both queues are empty; then unhandled rejections, whose handlers may queue more.
function processTicksAndRejections() {
  do {
    runTicks();
    ops.runMicrotasks();
  } while (tickHead < ticks.length || processRejections());
}

class UnhandledPromiseRejection extends Error {
  constructor(reason) {
    super(
      'This error originated either by throwing inside of an async function without a catch block, or by ' +
        'rejecting a promise which was not handled with .catch(). The promise rejected with the reason ' +
        `"${describeReason(reason)}".`,
    );
    this.code = 'ERR_UNHANDLED_REJECTION';
  }
}
UnhandledPromiseRejection.prototype.name = 'UnhandledPromiseRejection';

// How V8 names a value without running its code: `#<Ctor>` for objects.
function describeReason(reason) {
  if (reason !== null && typeof reason === 'object') {
    let name = 'Object';
    try {
      const ctor = reason.constructor;
      if (typeof ctor === 'function' && ctor.name) name = ctor.name;
    } catch {
      // A throwing getter: keep `Object`.
    }
    return `#<${name}>`;
  }
  try {
    return String(reason);
  } catch {
    return typeof reason;
  }
}

function isErrorLike(value) {
  try {
    return value !== null && typeof value === 'object' && typeof value.stack === 'string';
  } catch {
    return false;
  }
}

// Rejections nobody handled by the end of the checkpoint (handled ones have dropped out).
function processRejections() {
  const rejected = ops.takeRejections();
  for (const promise of rejected) {
    const reason = ops.promiseResult(promise);
    let handled;
    try {
      handled = process.emit('unhandledRejection', reason, promise);
    } catch (err) {
      triggerUncaughtException(err, false);
      continue;
    }
    if (!handled && electronErrors) {
      warnUnhandledRejection(reason);
    } else if (!handled) {
      triggerUncaughtException(isErrorLike(reason) ? reason : new UnhandledPromiseRejection(reason), true);
    }
  }
  return rejected.length > 0;
}

// --- Electron's error policy (ErrorPolicy::Electron) ------------------------------------------

const electronErrors = ops.errorPolicy() === 'electron';
let rejectionId = 0;

// Node's `--unhandled-rejections=warn`, which Electron runs with: two warnings, the reason and
// then the generic text.
function warnUnhandledRejection(reason) {
  rejectionId++;
  try {
    process.emitWarning(isErrorLike(reason) ? reason.stack : describeError(reason), 'UnhandledPromiseRejectionWarning');
  } catch {
    // A reason that cannot be printed is skipped, as Node does.
  }
  const warning = new Error(
    'Unhandled promise rejection. This error originated either by throwing inside of an async function ' +
      'without a catch block, or by rejecting a promise which was not handled with .catch(). To terminate ' +
      'the node process on unhandled promise rejection, use the CLI flag `--unhandled-rejections=strict` ' +
      `(see https://nodejs.org/api/cli.html#cli_unhandled_rejections_mode). (rejection id: ${rejectionId})`,
  );
  warning.name = 'UnhandledPromiseRejectionWarning';
  process.emitWarning(warning);
}

function describeError(value) {
  try {
    return String(value);
  } catch {
    return typeof value;
  }
}

// Electron's lib/browser/init.ts: a default 'uncaughtException' listener (so the count is never 0)
// that shows an error box unless the app added its own listener.
function showErrorBox(title, content) {
  const loader = require('internal/loader');
  if (loader.builtinName('electron') !== null) {
    const electron = loader.requireBuiltin('electron');
    if (electron.dialog && typeof electron.dialog.showErrorBox === 'function') {
      electron.dialog.showErrorBox(title, content);
      return;
    }
  }
  ops.writeStdio(2, `${title}\n${content}\n`);
}

if (electronErrors) {
  process.on('uncaughtException', function electronDefaultUncaughtException(error) {
    if (process.listenerCount('uncaughtException') > 1) return;
    const stack = error ? error.stack || `${error.name}: ${error.message}` : `Error: ${error}`;
    showErrorBox('A JavaScript error occurred in the main process', `Uncaught Exception:\n${stack}`);
  });
}

// --- Uncaught exceptions and exit -----------------------------------------------------------

function fatalText(err) {
  try {
    if (isErrorLike(err)) {
      let text = inspect(err);
      if (err instanceof SyntaxError && err.fileName && err.lineNumber) text = `${err.fileName}:${err.lineNumber}\n${text}`;
      return text;
    }
    let text = inspect(err);
    if (err === null || (typeof err !== 'object' && typeof err !== 'function')) {
      text += '\n(Use `node --trace-uncaught ...` to show where the exception was thrown)';
    }
    return text;
  } catch {
    try {
      return formatStack(err);
    } catch {
      return '[uncaught exception that cannot be printed]';
    }
  }
}

function printFatal(err) {
  ops.writeStdio(2, `${fatalText(err)}\n\nNode.js ${NODE_VERSION}\n`);
}

function triggerUncaughtException(err, fromPromise) {
  if (process.listenerCount('uncaughtException') > 0) {
    try {
      process.emit('uncaughtException', err, fromPromise ? 'unhandledRejection' : 'uncaughtException');
      return;
    } catch (inner) {
      printFatal(inner);
      ops.terminate(kExceptionInFatalExceptionHandler);
    }
  }
  try {
    if (!process._exiting) {
      process._exiting = true;
      process.exitCode = kGenericUserError;
      process.emit('exit', kGenericUserError);
    }
  } catch {
    // Node ignores an error from an 'exit' listener here.
  }
  printFatal(err);
  ops.terminate(exitCodeNumber(kGenericUserError));
}

function emitBeforeExit() {
  if (!process._exiting) process.emit('beforeExit', exitCodeNumber());
}

// `unsettledMain`: the URL of the main ES module if its evaluation never finished (a top-level
// `await` that never settled), else null.
function emitExit(unsettledMain) {
  if (unsettledMain !== null) {
    ops.writeStdio(2, `Warning: Detected unsettled top-level await at ${unsettledMain}\n`);
    if (exitCode === undefined || exitCode === null) exitCode = kUnsettledTopLevelAwait;
  }
  if (!process._exiting) {
    process._exiting = true;
    try {
      process.emit('exit', exitCodeNumber());
    } catch (err) {
      triggerUncaughtException(err, false);
    }
  }
  return exitCodeNumber();
}

// --- Warnings -------------------------------------------------------------------------------

process.emitWarning = function emitWarning(warning, type, code, ctor) {
  let detail;
  if (type !== null && typeof type === 'object' && !Array.isArray(type)) {
    ctor = type.ctor;
    code = type.code;
    if (typeof type.detail === 'string') detail = type.detail;
    type = type.type || 'Warning';
  } else if (typeof type === 'function') {
    ctor = type;
    code = undefined;
    type = 'Warning';
  }
  if (type !== undefined && typeof type !== 'string') throw invalidArgType('type', 'string', type);
  if (typeof code === 'function') {
    ctor = code;
    code = undefined;
  } else if (code !== undefined && typeof code !== 'string') {
    throw invalidArgType('code', 'string', code);
  }
  if (typeof warning === 'string') {
    const message = warning;
    warning = new Error(message);
    warning.name = String(type || 'Warning');
    if (code !== undefined) warning.code = code;
    if (detail !== undefined) warning.detail = detail;
  } else if (!(warning instanceof Error)) {
    throw invalidArgType('warning', 'string or an instance of Error', warning);
  }
  if (warning.name === 'DeprecationWarning') {
    if (process.noDeprecation) return;
    if (process.throwDeprecation) throw warning;
  }
  process.nextTick(() => process.emit('warning', warning));
};

let traceHintShown = false;

// Node's default 'warning' listener: `(node:<pid>) [code] Name: message` on stderr.
function onWarning(warning) {
  if (!(warning instanceof Error)) return;
  const deprecation = warning.name === 'DeprecationWarning';
  if (deprecation && process.noDeprecation) return;
  let text = `(node:${process.pid}) `;
  if (warning.code) text += `[${warning.code}] `;
  text += `${warning.name}: ${warning.message}`;
  if (typeof warning.detail === 'string') text += `\n${warning.detail}`;
  if (!traceHintShown) {
    traceHintShown = true;
    const flag = deprecation ? '--trace-deprecation' : '--trace-warnings';
    text += `\n(Use \`node ${flag} ...\` to show where the warning was created)`;
  }
  ops.writeStdio(2, `${text}\n`);
}
process.on('warning', onWarning);

// --- stdout and stderr ----------------------------------------------------------------------

// A synchronous writer for fd 1 or 2, as Node's stdout/stderr are for files and pipes.
function makeStdio(fd, tty) {
  const stream = new EventEmitter();
  stream.fd = fd;
  stream.writable = true;
  stream.write = function write(chunk, encoding, callback) {
    if (typeof encoding === 'function') {
      callback = encoding;
      encoding = undefined;
    }
    if (typeof chunk === 'string') {
      const normalized = normalizeEncoding(encoding);
      if (normalized === undefined) {
        const err = new TypeError(`Unknown encoding: ${encoding}`);
        err.code = 'ERR_UNKNOWN_ENCODING';
        throw err;
      }
      if (normalized !== 'utf8') chunk = encodeString(chunk, normalized);
    } else if (!(chunk instanceof Uint8Array)) {
      throw invalidArgType('chunk', 'string or an instance of Buffer or Uint8Array', chunk);
    }
    ops.writeStdio(fd, chunk);
    if (typeof callback === 'function') process.nextTick(callback, null);
    return true;
  };
  stream.end = function end(chunk, encoding, callback) {
    if (typeof chunk === 'function') {
      callback = chunk;
      chunk = undefined;
    } else if (typeof encoding === 'function') {
      callback = encoding;
      encoding = undefined;
    }
    if (chunk !== undefined && chunk !== null) stream.write(chunk, encoding);
    if (typeof callback === 'function') process.nextTick(callback);
    return stream;
  };
  if (tty) {
    stream.isTTY = true;
    const size = () => ops.ttySize(fd) || [80, 24];
    Object.defineProperty(stream, 'columns', { get: () => size()[0], enumerable: true, configurable: true });
    Object.defineProperty(stream, 'rows', { get: () => size()[1], enumerable: true, configurable: true });
    stream.getWindowSize = size;
  }
  return stream;
}

process.stdout = makeStdio(1, info.tty[1]);
process.stderr = makeStdio(2, info.tty[2]);

// What argv[1] is when an extension's setup script names something other than the script;
// `null` for no argument there at all (a packaged app).
let mainArgument;
function setMainArgument(value) {
  mainArgument = value;
}

// Called by the bootstrap before the main script runs: argv[1] is the script, as in Node.
function setMainFilename(filename) {
  if (mainArgument !== null) process.argv.splice(1, 0, mainArgument ?? filename);
}

module.exports = {
  process,
  EventEmitter,
  setMainArgument,
  setMainFilename,
  processTicksAndRejections,
  triggerUncaughtException,
  emitBeforeExit,
  emitExit,
};
