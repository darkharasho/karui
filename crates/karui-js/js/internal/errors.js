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

// Builds a Node-style error from the raw object an op throws:
// { code, errno, syscall, path, dest, message }. System errors (with a syscall) get Node's
// message `ENOENT: no such file or directory, open '<path>'`; others keep their message.
function fromOpError(raw) {
  let message = raw.message;
  if (raw.syscall !== undefined) {
    message = `${raw.code}: ${raw.message}, ${raw.syscall}`;
    if (raw.path !== undefined) message += ` '${raw.path}'`;
    if (raw.dest !== undefined) message += ` -> '${raw.dest}'`;
  }
  const err = new Error(message);
  // Node's property order: errno, code, syscall, path, dest.
  for (const key of ['errno', 'code', 'syscall', 'path', 'dest']) {
    if (raw[key] !== undefined) err[key] = raw[key];
  }
  return err;
}

// The `    at …` frame lines of a stack: V8's form (what the engine writes) as they are, and
// SpiderMonkey's `fn@file:line:col` lines (a stack from another realm, say) turned into them.
// Other lines (the `Name: message` head) are left out.
function stackFrames(stack) {
  const frames = [];
  for (const line of String(stack).split('\n')) {
    if (/^\s+at /.test(line)) {
      frames.push(`    at ${line.replace(/^\s+at /, '')}`);
    } else if (/^[^\s@]*@.*:\d+:\d+$/.test(line)) {
      const at = line.indexOf('@');
      const fn = line.slice(0, at);
      const location = line.slice(at + 1);
      frames.push(fn ? `    at ${fn} (${location})` : `    at ${location}`);
    }
  }
  return frames;
}

// `Error: message` and the error's frames, as Node prints an uncaught error.
function formatStack(err) {
  let head;
  try {
    head = String(err);
  } catch {
    head = '[unprintable error]';
  }
  const stack = typeof err.stack === 'string' ? err.stack : '';
  return [head, ...stackFrames(stack)].join('\n');
}

// Node's description of the value a bad argument got: `Received type string ('x')`.
function describeReceived(value) {
  if (value == null) return ` Received ${value}`;
  if (typeof value === 'function') return ` Received function ${value.name}`;
  if (typeof value === 'object') {
    const name = value.constructor && value.constructor.name;
    return name ? ` Received an instance of ${name}` : ' Received [Object: null prototype]';
  }
  let shown;
  if (typeof value === 'string') {
    shown = `'${value.length > 28 ? `${value.slice(0, 25)}...` : value}'`;
  } else {
    if (typeof value === 'bigint') shown = `${value}n`;
    else if (Object.is(value, -0)) shown = '-0';
    else shown = String(value);
    if (shown.length > 28) shown = `${shown.slice(0, 25)}...`;
  }
  return ` Received type ${typeof value} (${shown})`;
}

function coded(Ctor, code, message) {
  const err = new Ctor(message);
  err.code = code;
  return err;
}

// Node's ERR_INVALID_ARG_TYPE for one expected type: `The "name" argument must be of type <type>.`
function invalidArgType(name, type, value) {
  return coded(TypeError, 'ERR_INVALID_ARG_TYPE', `The "${name}" argument must be of type ${type}.${describeReceived(value)}`);
}

// ERR_INVALID_ARG_TYPE for a class: `The "name" argument must be an instance of <Class>.`
function invalidArgInstance(name, className, value) {
  return coded(TypeError, 'ERR_INVALID_ARG_TYPE', `The "${name}" argument must be an instance of ${className}.${describeReceived(value)}`);
}

// Node's ERR_OUT_OF_RANGE: `The value of "name" is out of range. It must be <range>. Received <value>`
function outOfRange(name, range, value) {
  const received = typeof value === 'string' ? `'${value}'` : typeof value === 'bigint' ? `${value}n` : String(value);
  return coded(RangeError, 'ERR_OUT_OF_RANGE', `The value of "${name}" is out of range. It must be ${range}. Received ${received}`);
}

// --- Node's coded errors (lib/internal/errors.js) --------------------------------------------
//
// The messages and determineSpecificType are adapted from Node v24.22.3 lib/internal/errors.js
// (MIT, Copyright Node.js contributors; see js/vendor/LICENSES.md).
//
// `new codes.ERR_X(...args)`: an error of the code's class whose message is built from the
// arguments as Node builds it, with `code` as an own property and `String(err)` being
// `Name [ERR_X]: message`. A code with more than one class has the others as properties
// (`codes.ERR_INVALID_ARG_VALUE.RangeError`).

const codes = {};

// Set on the errors made from `codes`.
const kIsNodeError = Symbol('kIsNodeError');

let lazyInspect;
function inspect(value, options) {
  lazyInspect ??= require('internal/util/inspect').inspect;
  return lazyInspect(value, options);
}

function makeNodeError(Base, key, message) {
  class NodeError extends Base {
    constructor(...args) {
      super();
      Object.defineProperty(this, 'message', {
        value: typeof message === 'function' ? Reflect.apply(message, this, args) : formatMessage(message, args),
        enumerable: false,
        writable: true,
        configurable: true,
      });
      this.code = key;
      // The stack starts at the caller, as V8's does for Node's errors, and its first line is
      // `Name [code]: message`, as Node's.
      Object.defineProperty(this, 'name', { value: `${Base.name} [${key}]`, configurable: true, writable: true });
      Error.captureStackTrace?.(this, new.target);
      delete this.name;
    }

    get [kIsNodeError]() {
      return true;
    }

    toString() {
      return `${this.name} [${key}]: ${this.message}`;
    }
  }
  // Instances show as the base class (`TypeError`), as in Node.
  Object.defineProperty(NodeError.prototype, 'name', { value: Base.name, enumerable: false, writable: true, configurable: true });
  Object.defineProperty(NodeError, 'name', { value: Base.name });
  return NodeError;
}

function formatMessage(message, args) {
  let i = 0;
  return message.replace(/%[sd]/g, () => String(args[i++]));
}

function E(key, message, Base, ...others) {
  codes[key] = makeNodeError(Base, key, message);
  for (const Other of others) codes[key][Other.name] = makeNodeError(Other, key, message);
}

const kTypes = ['string', 'function', 'number', 'object', 'Function', 'Object', 'boolean', 'bigint', 'symbol'];
const classRegExp = /^[A-Z][a-zA-Z0-9]*$/;

function formatList(array, type = 'and') {
  switch (array.length) {
    case 0:
      return '';
    case 1:
      return `${array[0]}`;
    case 2:
      return `${array[0]} ${type} ${array[1]}`;
    case 3:
      return `${array[0]}, ${array[1]}, ${type} ${array[2]}`;
    default:
      return `${array.slice(0, -1).join(', ')}, ${type} ${array[array.length - 1]}`;
  }
}

// Node's description of a received value: `type string ('x')`, `an instance of Foo`, ...
function determineSpecificType(value) {
  if (value === null) return 'null';
  if (value === undefined) return 'undefined';
  const type = typeof value;
  switch (type) {
    case 'bigint':
      return `type bigint (${value}n)`;
    case 'number':
      if (value === 0) return 1 / value === -Infinity ? 'type number (-0)' : 'type number (0)';
      return `type number (${value})`;
    case 'boolean':
      return value ? 'type boolean (true)' : 'type boolean (false)';
    case 'symbol':
      return `type symbol (${String(value)})`;
    case 'function':
      return `function ${value.name}`;
    case 'object': {
      const name = value.constructor?.name;
      if (typeof name === 'string' && name !== '') return `an instance of ${name}`;
      return `${inspect(value, { depth: -1 })}`;
    }
    case 'string':
      if (value.length > 28) value = `${value.slice(0, 25)}...`;
      if (value.indexOf("'") === -1) return `type string ('${value}')`;
      return `type string (${JSON.stringify(value)})`;
    default: {
      let shown = inspect(value, { colors: false });
      if (shown.length > 28) shown = `${shown.slice(0, 25)}...`;
      return `type ${type} (${shown})`;
    }
  }
}

function addNumericalSeparator(val) {
  let res = '';
  let i = val.length;
  const start = val[0] === '-' ? 1 : 0;
  for (; i >= start + 4; i -= 3) res = `_${val.slice(i - 3, i)}${res}`;
  return `${val.slice(0, i)}${res}`;
}

E('ERR_AMBIGUOUS_ARGUMENT', 'The "%s" argument is ambiguous. %s', TypeError);
E('ERR_BUFFER_OUT_OF_BOUNDS', (name = undefined) => {
  if (name) return `"${name}" is outside of buffer bounds`;
  return 'Attempt to access memory outside buffer bounds';
}, RangeError);
E('ERR_BUFFER_TOO_LARGE', 'Cannot create a Buffer larger than %s bytes', RangeError);
E('ERR_CHILD_PROCESS_STDIO_MAXBUFFER', '%s maxBuffer length exceeded', RangeError);
E('ERR_CRYPTO_HASH_FINALIZED', 'Digest already called', Error);
E('ERR_CRYPTO_HASH_UPDATE_FAILED', 'Hash update failed', Error);
E('ERR_CRYPTO_INVALID_DIGEST', 'Invalid digest: %s', TypeError);
E('ERR_CRYPTO_TIMING_SAFE_EQUAL_LENGTH', 'Input buffers must have the same byte length', RangeError);
E('ERR_FEATURE_UNAVAILABLE_ON_PLATFORM', 'The feature %s is unavailable on the current platform, which is being used to run Node.js', TypeError);
E('ERR_FALSY_VALUE_REJECTION', function (reason) {
  this.reason = reason;
  return 'Promise was rejected with falsy value';
}, Error);
E('ERR_HTTP_HEADERS_SENT', 'Cannot %s headers after they are sent to the client', Error);
E('ERR_HTTP_INVALID_STATUS_CODE', 'Invalid status code: %s', RangeError);
E('ERR_INCOMPATIBLE_OPTION_PAIR', 'Option "%s" cannot be used in combination with option "%s"', TypeError);
E('ERR_INVALID_ARG_TYPE', (name, expected, actual) => {
  if (!Array.isArray(expected)) expected = [expected];
  let msg = 'The ';
  if (name.endsWith(' argument')) {
    msg += `${name} `;
  } else {
    msg += `"${name}" ${name.includes('.') ? 'property' : 'argument'} `;
  }
  msg += 'must be ';
  const types = [];
  const instances = [];
  const other = [];
  for (const value of expected) {
    if (kTypes.includes(value)) types.push(value.toLowerCase());
    else if (classRegExp.test(value)) instances.push(value);
    else other.push(value);
  }
  if (instances.length > 0) {
    const pos = types.indexOf('object');
    if (pos !== -1) {
      types.splice(pos, 1);
      instances.push('Object');
    }
  }
  if (types.length > 0) {
    msg += `${types.length > 1 ? 'one of type' : 'of type'} ${formatList(types, 'or')}`;
    if (instances.length > 0 || other.length > 0) msg += ' or ';
  }
  if (instances.length > 0) {
    msg += `an instance of ${formatList(instances, 'or')}`;
    if (other.length > 0) msg += ' or ';
  }
  if (other.length > 0) {
    if (other.length > 1) {
      msg += `one of ${formatList(other, 'or')}`;
    } else {
      if (other[0].toLowerCase() !== other[0]) msg += 'an ';
      msg += `${other[0]}`;
    }
  }
  return `${msg}. Received ${determineSpecificType(actual)}`;
}, TypeError);
E('ERR_INVALID_ARG_VALUE', (name, value, reason = 'is invalid') => {
  let inspected = inspect(value);
  if (inspected.length > 128) inspected = `${inspected.slice(0, 128)}...`;
  return `The ${name.includes('.') ? 'property' : 'argument'} '${name}' ${reason}. Received ${inspected}`;
}, TypeError, RangeError);
E('ERR_INVALID_FILE_URL_HOST', 'File URL host must be "localhost" or empty on %s', TypeError);
E('ERR_INVALID_FILE_URL_PATH', function (reason, input) {
  this.input = input;
  return `File URL path ${reason}`;
}, TypeError);
E('ERR_INVALID_RETURN_VALUE', (input, name, value) =>
  `Expected ${input} to be returned from the "${name}" function but got ${determineSpecificType(value)}.`, TypeError, RangeError);
E('ERR_INVALID_THIS', 'Value of "this" must be of type %s', TypeError);
E('ERR_INVALID_URL', function (input, base = null) {
  this.input = input;
  if (base != null) this.base = base;
  return 'Invalid URL';
}, TypeError);
E('ERR_INVALID_URL_SCHEME', (expected) => {
  if (typeof expected === 'string') expected = [expected];
  const res = expected.length === 2 ? `one of scheme ${expected[0]} or ${expected[1]}` : `of scheme ${expected[0]}`;
  return `The URL must be ${res}`;
}, TypeError);
E('ERR_INVALID_URI', 'URI malformed', URIError);
E('ERR_METHOD_NOT_IMPLEMENTED', 'The %s method is not implemented', Error);
E('ERR_STREAM_DESTROYED', 'Cannot call %s after a stream was destroyed', Error);
E('ERR_MISSING_ARGS', (...args) => {
  const len = args.length;
  const wrap = (a) => `"${a}"`;
  args = args.map((a) => (Array.isArray(a) ? a.map(wrap).join(' or ') : wrap(a)));
  return `The ${formatList(args)} argument${len > 1 ? 's' : ''} must be specified`;
}, TypeError);
E('ERR_OUT_OF_RANGE', (str, range, input, replaceDefaultBoolean = false) => {
  let msg = replaceDefaultBoolean ? str : `The value of "${str}" is out of range.`;
  let received;
  if (Number.isInteger(input) && Math.abs(input) > 2 ** 32) {
    received = addNumericalSeparator(String(input));
  } else if (typeof input === 'bigint') {
    received = String(input);
    if (input > 2n ** 32n || input < -(2n ** 32n)) received = addNumericalSeparator(received);
    received += 'n';
  } else {
    received = inspect(input);
  }
  msg += ` It must be ${range}. Received ${received}`;
  return msg;
}, RangeError);
E('ERR_SERVER_ALREADY_LISTEN', 'Listen method has been called more than once without closing.', Error);
E('ERR_SERVER_NOT_RUNNING', 'Server is not running.', Error);
E('ERR_SOCKET_BAD_PORT', (name, port, allowZero = true) => {
  const operator = allowZero ? '>=' : '>';
  return `${name} should be ${operator} 0 and < 65536. Received ${determineSpecificType(port)}.`;
}, RangeError);
E('ERR_SOCKET_CLOSED_BEFORE_CONNECTION', 'Socket closed before the connection was established', Error);
E('ERR_STREAM_WRITE_AFTER_END', 'write after end', Error);
E('ERR_UNHANDLED_ERROR', (err = undefined) => {
  const msg = 'Unhandled error.';
  if (err === undefined) return msg;
  return `${msg} (${err})`;
}, Error);
E('ERR_UNKNOWN_SIGNAL', 'Unknown signal: %s', TypeError);

// Node's SystemError (`SystemError [ERR_FS_EISDIR]: Path is a directory: rm returned EISDIR (is a
// directory) /x`): `prefix` is the code's message, and `context` is `{ code, message, path, dest,
// syscall, errno }`, kept as `info`, with errno, syscall, path and dest readable on the error.
function systemError(key, prefix, context) {
  let message = `${prefix}: ${context.syscall} returned ${context.code} (${context.message})`;
  if (context.path !== undefined) message += ` ${context.path}`;
  if (context.dest !== undefined) message += ` => ${context.dest}`;
  const err = new Error(message);
  err.code = key;
  Object.defineProperties(err, {
    [kIsNodeError]: { value: true, enumerable: false, writable: false, configurable: true },
    name: { value: 'SystemError', enumerable: false, writable: true, configurable: true },
    info: { value: context, enumerable: true, configurable: true, writable: false },
    toString: {
      value() {
        return `${this.name} [${key}]: ${this.message}`;
      },
      enumerable: false,
      writable: true,
      configurable: true,
    },
  });
  for (const field of ['errno', 'syscall', 'path', 'dest']) {
    if (field !== 'errno' && field !== 'syscall' && context[field] === undefined) continue;
    Object.defineProperty(err, field, {
      get() {
        return context[field];
      },
      set(value) {
        context[field] = value;
      },
      enumerable: true,
      configurable: true,
    });
  }
  return err;
}

// Node's ErrnoException: `<syscall> <code>` for a libuv error (`raw` is an op error's plain
// `{ code, errno }`), as in `spawn ENOENT` or `write EPIPE`.
function errnoException(raw, syscall, original = undefined) {
  const message = original ? `${syscall} ${raw.code} ${original}` : `${syscall} ${raw.code}`;
  const err = new Error(message);
  err.errno = raw.errno;
  err.code = raw.code;
  err.syscall = syscall;
  return err;
}

// Node's exceptionWithHostPort (`withMessage` false: `connect ECONNREFUSED 127.0.0.1:80`) and
// uvExceptionWithHostPort (`withMessage` true: `listen EADDRINUSE: address already in use
// :::80`), from an op error's plain `{ code, errno, message }`.
function exceptionWithHostPort(raw, syscall, address, port, withMessage = false) {
  let details = '';
  if (port && port > 0) details = ` ${address}:${port}`;
  else if (address) details = ` ${address}`;
  const head = withMessage ? `${syscall} ${raw.code}: ${raw.message}` : `${syscall} ${raw.code}`;
  const err = new Error(`${head}${details}`);
  if (withMessage) {
    err.code = raw.code;
    err.errno = raw.errno;
  } else {
    err.errno = raw.errno;
    err.code = raw.code;
  }
  err.syscall = syscall;
  err.address = address;
  if (port) err.port = port;
  return err;
}

// Node's AbortError (not the DOMException of the same name).
class AbortError extends Error {
  constructor(message = 'The operation was aborted', options = undefined) {
    if (options !== undefined && typeof options !== 'object') {
      throw new codes.ERR_INVALID_ARG_TYPE('options', 'Object', options);
    }
    super(message, options);
    this.code = 'ABORT_ERR';
    this.name = 'AbortError';
  }
}

module.exports = {
  fromOpError,
  errnoException,
  exceptionWithHostPort,
  systemError,
  formatStack,
  stackFrames,
  coded,
  invalidArgType,
  invalidArgInstance,
  outOfRange,
  codes,
  kIsNodeError,
  AbortError,
  determineSpecificType,
  formatList,
};
