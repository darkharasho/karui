'use strict';
// `contextBridge` (decision D5): emulated in the page's world. `exposeInMainWorld` defines a frozen
// copy of the API on `window`. Functions are wrapped so their arguments and results are copied
// again, and a promise's value is copied when it settles. Nothing but the copy is reachable from
// the page, so the preload's closure (and `ipcRenderer`) stays private.

const codec = require('shared/codec');

const { Object, Array, Promise, Error, Date, RegExp, Map, Set, ArrayBuffer, Reflect } = globalThis;
const { defineProperty, freeze, getPrototypeOf, keys, prototype: objectPrototype } = Object;
const hasOwn = (o, k) => objectPrototype.hasOwnProperty.call(o, k);
const isArray = Array.isArray;
const isView = ArrayBuffer.isView;

function isPromise(value) {
  return value instanceof Promise;
}

function isCloneableBuiltin(value) {
  return (
    value instanceof Date ||
    value instanceof RegExp ||
    value instanceof Map ||
    value instanceof Set ||
    value instanceof ArrayBuffer ||
    isView(value) ||
    value instanceof Error
  );
}

// A copy of `value` for the other side. `seen` maps originals to copies (cycles, sharing).
function copy(value, seen) {
  switch (typeof value) {
    case 'function':
      return wrapFunction(value);
    case 'object':
      break;
    default:
      return value;
  }
  if (value === null) return value;
  if (seen.has(value)) return seen.get(value);
  if (isPromise(value)) {
    return new Promise((resolve, reject) => {
      value.then(
        (v) => resolve(copy(v, new Map())),
        (e) => reject(copy(e, new Map())),
      );
    });
  }
  if (isCloneableBuiltin(value)) {
    // Built-ins go through the clone algorithm (it refuses what can't be cloned).
    return codec.decode(codec.encode(value));
  }
  const result = isArray(value) ? new Array(value.length) : {};
  seen.set(value, result);
  for (const key of keys(value)) {
    // Own enumerable properties; getters are read once, as the bridge does.
    defineProperty(result, key, { value: copy(value[key], seen), writable: true, enumerable: true, configurable: true });
  }
  return freeze(result);
}

function wrapFunction(fn) {
  const wrapper = function (...args) {
    const copied = args.map((arg) => copy(arg, new Map()));
    return copy(Reflect.apply(fn, undefined, copied), new Map());
  };
  return wrapper;
}

function createContextBridge(window) {
  return {
    exposeInMainWorld(key, api) {
      if (typeof key !== 'string') throw new Error('The first argument must be a string');
      if (hasOwn(window, key)) {
        throw new Error('Cannot bind an API on top of an existing property on the window object');
      }
      defineProperty(window, key, {
        value: copy(api, new Map()),
        writable: false,
        configurable: false,
        enumerable: true,
      });
    },
    exposeInIsolatedWorld() {
      throw new Error('contextBridge.exposeInIsolatedWorld is not supported by Rustron');
    },
  };
}

module.exports = { createContextBridge };
