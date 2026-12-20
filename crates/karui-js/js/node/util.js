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

// node:util: format/inspect (internal/util/inspect.js), promisify, callbackify, deprecate,
// inherits, debuglog, isDeepStrictEqual (internal/util/comparisons.js), types (node:util/types),
// TextEncoder/TextDecoder and stripVTControlCharacters. promisify, callbackify, deprecate,
// inherits and debuglog follow Node v24.22.3 lib/util.js and lib/internal/util.js.

const {
  format,
  formatWithOptions,
  inspect,
  stripVTControlCharacters,
} = require('internal/util/inspect');
const { codes: { ERR_FALSY_VALUE_REJECTION, ERR_INVALID_ARG_TYPE } } = require('internal/errors');
const { validateFunction, validateString } = require('internal/validators');
const types = require('util/types');
const { TextEncoder, TextDecoder } = require('internal/web/text');

const kCustomPromisifiedSymbol = Symbol.for('nodejs.util.promisify.custom');
const kCustomPromisifyArgsSymbol = Symbol('customPromisifyArgs');

let lazyProcess;
function getProcess() {
  lazyProcess ??= require('internal/process').process;
  return lazyProcess;
}

function nullPrototypeDescriptors(fn) {
  const descriptors = Object.getOwnPropertyDescriptors(fn);
  for (const descriptor of Object.values(descriptors)) Object.setPrototypeOf(descriptor, null);
  return descriptors;
}

function promisify(original) {
  validateFunction(original, 'original');

  if (original[kCustomPromisifiedSymbol]) {
    const fn = original[kCustomPromisifiedSymbol];
    validateFunction(fn, 'util.promisify.custom');
    return Object.defineProperty(fn, kCustomPromisifiedSymbol, {
      __proto__: null,
      value: fn,
      enumerable: false,
      writable: false,
      configurable: true,
    });
  }

  // Names to build an object from when the callback gets several values.
  const argumentNames = original[kCustomPromisifyArgsSymbol];

  function fn(...args) {
    return new Promise((resolve, reject) => {
      args.push((err, ...values) => {
        if (err) return reject(err);
        if (argumentNames !== undefined && values.length > 1) {
          const obj = {};
          for (let i = 0; i < argumentNames.length; i++) obj[argumentNames[i]] = values[i];
          resolve(obj);
        } else {
          resolve(values[0]);
        }
      });
      if (types.isPromise(Reflect.apply(original, this, args))) {
        getProcess().emitWarning('Calling promisify on a function that returns a Promise is likely a mistake.', 'DeprecationWarning', 'DEP0174');
      }
    });
  }

  Object.setPrototypeOf(fn, Object.getPrototypeOf(original));
  Object.defineProperty(fn, kCustomPromisifiedSymbol, {
    __proto__: null,
    value: fn,
    enumerable: false,
    writable: false,
    configurable: true,
  });
  return Object.defineProperties(fn, nullPrototypeDescriptors(original));
}
promisify.custom = kCustomPromisifiedSymbol;

const callbackifyOnRejected = (reason, cb) => {
  // `null` means "no error" to a callback, so a falsy rejection is wrapped.
  if (!reason) reason = new ERR_FALSY_VALUE_REJECTION(reason);
  return cb(reason);
};

function callbackify(original) {
  validateFunction(original, 'original');

  function callbackified(...args) {
    const maybeCb = args.pop();
    validateFunction(maybeCb, 'last argument');
    const cb = maybeCb.bind(this);
    Reflect.apply(original, this, args).then(
      (ret) => getProcess().nextTick(cb, null, ret),
      (rej) => getProcess().nextTick(callbackifyOnRejected, rej, cb),
    );
  }

  const descriptors = nullPrototypeDescriptors(original);
  if (typeof descriptors.length.value === 'number') descriptors.length.value++;
  if (typeof descriptors.name.value === 'string') descriptors.name.value += 'Callbackified';
  Object.defineProperties(callbackified, descriptors);
  return callbackified;
}

// Codes already warned about, so each warns once.
const codesWarned = new Set();

function deprecate(fn, msg, code, useEmitSync, modifyPrototype = true) {
  if (code !== undefined) validateString(code, 'code');

  let warned = false;
  function emitDeprecationWarning() {
    if (warned) return;
    warned = true;
    const process = getProcess();
    if (code !== undefined) {
      if (!codesWarned.has(code)) {
        process.emitWarning(msg, 'DeprecationWarning', code, deprecated);
        codesWarned.add(code);
      }
    } else {
      process.emitWarning(msg, 'DeprecationWarning', deprecated);
    }
  }

  function deprecated(...args) {
    if (!getProcess().noDeprecation) emitDeprecationWarning();
    if (new.target) return Reflect.construct(fn, args, new.target);
    return Reflect.apply(fn, this, args);
  }

  if (modifyPrototype) {
    Object.setPrototypeOf(deprecated, fn);
    if (fn.prototype) deprecated.prototype = fn.prototype;
    Object.defineProperty(deprecated, 'length', { __proto__: null, ...Object.getOwnPropertyDescriptor(fn, 'length') });
  }
  return deprecated;
}

function inherits(ctor, superCtor) {
  if (ctor === undefined || ctor === null) throw new ERR_INVALID_ARG_TYPE('ctor', 'Function', ctor);
  if (superCtor === undefined || superCtor === null) throw new ERR_INVALID_ARG_TYPE('superCtor', 'Function', superCtor);
  if (superCtor.prototype === undefined) {
    throw new ERR_INVALID_ARG_TYPE('superCtor.prototype', 'Object', superCtor.prototype);
  }
  Object.defineProperty(ctor, 'super_', { __proto__: null, value: superCtor, writable: true, configurable: true });
  Object.setPrototypeOf(ctor.prototype, superCtor.prototype);
}

// NODE_DEBUG=a,b* enables `debuglog('a')`; its lines go to stderr as `A <pid>: message`.
let debugEnabled;
const debugImpls = { __proto__: null };

function debuglogImpl(set) {
  if (debugImpls[set] === undefined) {
    if (debugEnabled === undefined) {
      const env = getProcess().env.NODE_DEBUG;
      if (env) {
        const pattern = env.replace(/[|\\{}()[\]^$+?.]/g, '\\$&').replaceAll('*', '.*').replaceAll(',', '$|^');
        const regex = new RegExp(`^${pattern}$`, 'i');
        debugEnabled = (name) => regex.test(name);
      } else {
        debugEnabled = () => false;
      }
    }
    debugImpls[set] = debugEnabled(set)
      ? function debug(...args) {
          const process = getProcess();
          process.stderr.write(format('%s %s: %s\n', set, process.pid, formatWithOptions({}, ...args)));
        }
      : () => {};
  }
  return debugImpls[set];
}

function debuglog(set, cb) {
  set = `${set}`.toUpperCase();
  let debug = (...args) => {
    debug = debuglogImpl(set);
    if (typeof cb === 'function') cb(debug);
    return debug(...args);
  };
  const logger = (...args) => debug(...args);
  Object.defineProperty(logger, 'enabled', {
    __proto__: null,
    get() {
      return debuglogImpl(set) !== undefined && debugEnabled(set);
    },
    configurable: true,
    enumerable: true,
  });
  return logger;
}

let isDeepStrictEqualImpl;

module.exports = {
  callbackify,
  debug: debuglog,
  debuglog,
  deprecate,
  format,
  formatWithOptions,
  inherits,
  inspect,
  isArray: deprecate(Array.isArray, 'The `util.isArray` API is deprecated. Please use `Array.isArray()` instead.', 'DEP0044'),
  isDeepStrictEqual(a, b, skipPrototype) {
    isDeepStrictEqualImpl ??= require('internal/util/comparisons').isDeepStrictEqual;
    return isDeepStrictEqualImpl(a, b, skipPrototype);
  },
  promisify,
  stripVTControlCharacters,
  toUSVString(input) {
    return `${input}`.toWellFormed();
  },
  types,
  TextDecoder,
  TextEncoder,
};
