'use strict';
// The IPC codec (decision D4): a tagged-JSON form of the structured clone algorithm, the same on
// both sides of a window's IPC. `encode(value) -> string`, `decode(text) -> value`.
//
// Wire form: JSON of { v: 1, root, refs }. A node is a JSON primitive (null, a boolean, a finite
// number other than -0, a string) or a tagged array:
//   ["u"] undefined          ["n", "NaN"|"Infinity"|"-Infinity"|"-0"]     ["b", "<decimal>"] BigInt
//   ["r", i] the object refs[i] (every object is stored once, so cycles and sharing survive)
// and refs hold the objects:
//   ["w", "number"|"string"|"boolean"|"bigint", node] a primitive wrapper object
//   ["o", [[key, node]…]] plain object (own enumerable string keys; the prototype is not kept)
//   ["a", length, [[key, node]…]] array (holes stay holes; other own enumerable keys are kept)
//   ["d", node] Date (the time value)         ["x", source, flags] RegExp
//   ["m", [[k, v]…]] Map                      ["s", [v…]] Set
//   ["ab", base64] ArrayBuffer
//   ["t", "Uint8Array"|…|"DataView", bufferNode, byteOffset, length] a view; length is elements
//        (bytes for DataView); the buffer is a ["r", i], shared by every view of it, and a Node
//        Buffer arrives as a Uint8Array, as in Electron
//   ["e", name, message, stack|null, causeNode|null] Error
// A function, symbol, WeakMap, Promise or other host object throws an Error with the
// message `An object could not be cloned.` (Electron's), naming nothing else.
//
// It runs in pages that may have replaced any global, so it takes every built-in it uses once, at
// load, and never touches a prototype afterwards. It is plain CommonJS (`module.exports`) with no
// requires, so the same source loads in the main process and inside the renderer runtime.

const {
  JSON: { parse: jsonParse, stringify: jsonStringify },
  Object: { keys: objectKeys, defineProperty, getPrototypeOf, prototype: ObjectPrototype },
  Array: { isArray, prototype: ArrayPrototype },
  Map: MapCtor,
  Set: SetCtor,
  Date: DateCtor,
  RegExp: RegExpCtor,
  ArrayBuffer: ArrayBufferCtor,
  DataView: DataViewCtor,
  Uint8Array: Uint8ArrayCtor,
  Error: ErrorCtor,
  String: StringCtor,
  Number: NumberCtor,
  Boolean: BooleanCtor,
  BigInt: BigIntCtor,
  Reflect: { apply, ownKeys, getOwnPropertyDescriptor },
  Symbol: { toStringTag },
} = globalThis;
const isInteger = NumberCtor.isInteger;

const call = (fn, self, ...args) => apply(fn, self, args);
const getter = (proto, key) => getOwnPropertyDescriptor(proto, key).get;

const arrayPush = ArrayPrototype.push;
const mapForEach = MapCtor.prototype.forEach;
const mapSet = MapCtor.prototype.set;
const setForEach = SetCtor.prototype.forEach;
const setAdd = SetCtor.prototype.add;
const mapGetSize = getter(MapCtor.prototype, 'size');
const setGetSize = getter(SetCtor.prototype, 'size');
const mapGet = MapCtor.prototype.get;
const dateGetTime = DateCtor.prototype.getTime;
const regExpSource = getter(RegExpCtor.prototype, 'source');
const regExpFlags = getter(RegExpCtor.prototype, 'flags');
const bufferByteLength = getter(ArrayBufferCtor.prototype, 'byteLength');
const isView = ArrayBufferCtor.isView;
const TypedArray = getPrototypeOf(Uint8ArrayCtor);
const typedArrayTag = getter(TypedArray.prototype, toStringTag);
const typedArrayBuffer = getter(TypedArray.prototype, 'buffer');
const typedArrayOffset = getter(TypedArray.prototype, 'byteOffset');
const typedArrayLength = getter(TypedArray.prototype, 'length');
const viewBuffer = getter(DataViewCtor.prototype, 'buffer');
const viewOffset = getter(DataViewCtor.prototype, 'byteOffset');
const viewLength = getter(DataViewCtor.prototype, 'byteLength');
const objectToString = ObjectPrototype.toString;
const numberValueOf = NumberCtor.prototype.valueOf;
const stringValueOf = StringCtor.prototype.valueOf;
const booleanValueOf = BooleanCtor.prototype.valueOf;
const bigintValueOf = BigIntCtor.prototype.valueOf;
const errorIsError = ErrorCtor.isError;
const errorStackGet = (error) => {
  const stack = error.stack;
  return typeof stack === 'string' ? stack : null;
};
const stringFromCharCode = StringCtor.fromCharCode;
const Math = globalThis.Math;
const bigintToString = BigIntCtor.prototype.toString;
const stringCharCodeAt = StringCtor.prototype.charCodeAt;

const ERROR_NAMES = {
  Error: ErrorCtor,
  EvalError: globalThis.EvalError,
  RangeError: globalThis.RangeError,
  ReferenceError: globalThis.ReferenceError,
  SyntaxError: globalThis.SyntaxError,
  TypeError: globalThis.TypeError,
  URIError: globalThis.URIError,
};
const VIEW_TYPES = {
  Int8Array: globalThis.Int8Array,
  Uint8Array: Uint8ArrayCtor,
  Uint8ClampedArray: globalThis.Uint8ClampedArray,
  Int16Array: globalThis.Int16Array,
  Uint16Array: globalThis.Uint16Array,
  Int32Array: globalThis.Int32Array,
  Uint32Array: globalThis.Uint32Array,
  Float32Array: globalThis.Float32Array,
  Float64Array: globalThis.Float64Array,
  BigInt64Array: globalThis.BigInt64Array,
  BigUint64Array: globalThis.BigUint64Array,
  DataView: DataViewCtor,
};
const hasOwn = (object, key) => getOwnPropertyDescriptor(object, key) !== undefined;

function cloneError() {
  return new ErrorCtor('An object could not be cloned.');
}

// A brand check: `read(value)` throws unless `value` is that kind of object.
function is(read, value) {
  try {
    read(value);
    return true;
  } catch {
    return false;
  }
}
const isDate = (v) => is((x) => call(dateGetTime, x), v);
const isRegExp = (v) => is((x) => call(regExpSource, x), v);
const isMap = (v) => is((x) => call(mapGetSize, x), v);
const isSet = (v) => is((x) => call(setGetSize, x), v);
const isArrayBuffer = (v) => is((x) => call(bufferByteLength, x), v);
const isDataView = (v) => is((x) => call(viewLength, x), v);

// --- Base64 ------------------------------------------------------------------------------------

const B64 = 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/';
const B64_CODES = new Uint8ArrayCtor(64);
for (let i = 0; i < 64; i++) B64_CODES[i] = call(stringCharCodeAt, B64, i);
const B64_LOOKUP = new Uint8ArrayCtor(256).fill(255);
for (let i = 0; i < 64; i++) B64_LOOKUP[B64_CODES[i]] = i;

function bytesToBase64(bytes) {
  const length = bytes.length;
  const parts = [];
  // Whole 3-byte groups, 3 KB at a time, so the string pieces stay small.
  for (let start = 0; start < length; start += 3072) {
    const end = Math.min(length, start + 3072);
    const codes = [];
    let i = start;
    for (; i + 2 < end; i += 3) {
      const v = (bytes[i] << 16) | (bytes[i + 1] << 8) | bytes[i + 2];
      call(arrayPush, codes, B64_CODES[v >> 18], B64_CODES[(v >> 12) & 63], B64_CODES[(v >> 6) & 63], B64_CODES[v & 63]);
    }
    if (i < end) {
      const rest = end - i;
      const v = (bytes[i] << 16) | (rest === 2 ? bytes[i + 1] << 8 : 0);
      call(arrayPush, codes, B64_CODES[v >> 18], B64_CODES[(v >> 12) & 63], rest === 2 ? B64_CODES[(v >> 6) & 63] : 61, 61);
    }
    call(arrayPush, parts, apply(stringFromCharCode, StringCtor, codes));
  }
  let out = '';
  for (let i = 0; i < parts.length; i++) out += parts[i];
  return out;
}

function base64ToBytes(text) {
  if (typeof text !== 'string' || text.length % 4 !== 0) throw new ErrorCtor('Malformed IPC payload');
  let padding = 0;
  if (text.length > 0 && call(stringCharCodeAt, text, text.length - 1) === 61) padding++;
  if (text.length > 1 && call(stringCharCodeAt, text, text.length - 2) === 61) padding++;
  const out = new Uint8ArrayCtor((text.length / 4) * 3 - padding);
  let n = 0;
  for (let i = 0; i < text.length; i += 4) {
    let v = 0;
    for (let j = 0; j < 4; j++) {
      const code = call(stringCharCodeAt, text, i + j);
      const digit = code === 61 ? 0 : B64_LOOKUP[code & 255];
      if (digit === 255 || code > 255) throw new ErrorCtor('Malformed IPC payload');
      v = (v << 6) | digit;
    }
    if (n < out.length) out[n++] = (v >> 16) & 255;
    if (n < out.length) out[n++] = (v >> 8) & 255;
    if (n < out.length) out[n++] = v & 255;
  }
  return out;
}

// --- encode ------------------------------------------------------------------------------------

function encode(value) {
  const ids = new MapCtor();
  const refs = [];

  function ref(object, build) {
    const known = call(mapGet, ids, object);
    if (known !== undefined) return ['r', known];
    const id = refs.length;
    call(mapSet, ids, object, id);
    call(arrayPush, refs, null);
    refs[id] = build();
    return ['r', id];
  }

  function entries(object) {
    const out = [];
    const keys = objectKeys(object);
    for (let i = 0; i < keys.length; i++) call(arrayPush, out, [keys[i], node(object[keys[i]])]);
    return out;
  }

  function node(v) {
    switch (typeof v) {
      case 'undefined':
        return ['u'];
      case 'boolean':
      case 'string':
        return v;
      case 'number':
        if (v !== v) return ['n', 'NaN'];
        if (v === Infinity) return ['n', 'Infinity'];
        if (v === -Infinity) return ['n', '-Infinity'];
        if (v === 0 && 1 / v < 0) return ['n', '-0'];
        return v;
      case 'bigint':
        return ['b', call(bigintToString, v)];
      case 'object':
        if (v === null) return null;
        return ref(v, () => describe(v));
      default:
        throw cloneError();
    }
  }

  function describe(v) {
    if (isArray(v)) {
      const items = [];
      const keys = objectKeys(v);
      for (let i = 0; i < keys.length; i++) call(arrayPush, items, [keys[i], node(v[keys[i]])]);
      return ['a', v.length, items];
    }
    if (isView(v)) {
      if (isDataView(v)) {
        return ['t', 'DataView', node(call(viewBuffer, v)), call(viewOffset, v), call(viewLength, v)];
      }
      const type = call(typedArrayTag, v);
      if (type === undefined || !hasOwn(VIEW_TYPES, type)) throw cloneError();
      return ['t', type, node(call(typedArrayBuffer, v)), call(typedArrayOffset, v), call(typedArrayLength, v)];
    }
    if (isArrayBuffer(v)) return ['ab', bytesToBase64(new Uint8ArrayCtor(v))];
    if (isDate(v)) return ['d', node(call(dateGetTime, v))];
    if (isRegExp(v)) return ['x', call(regExpSource, v), call(regExpFlags, v)];
    if (isMap(v)) {
      const items = [];
      call(mapForEach, v, (val, key) => {
        call(arrayPush, items, [node(key), node(val)]);
      });
      return ['m', items];
    }
    if (isSet(v)) {
      const items = [];
      call(setForEach, v, (val) => {
        call(arrayPush, items, node(val));
      });
      return ['s', items];
    }
    if (typeof errorIsError === 'function' ? errorIsError(v) : call(objectToString, v) === '[object Error]') {
      return describeError(v);
    }
    const wrapper = describeWrapper(v);
    if (wrapper) return wrapper;
    const tag = call(objectToString, v);
    if (tag !== '[object Object]' && !isPlainTag(tag)) throw cloneError();
    return ['o', entries(v)];
  }

  // Objects with a customised toString tag (a class with Symbol.toStringTag) are still plain
  // objects to structured clone; these built-ins are the ones it cannot clone. (A Proxy cannot be
  // told apart from pure JS, so one is cloned as the object it stands for.)
  function isPlainTag(tag) {
    return !(
      tag === '[object Promise]' ||
      tag === '[object WeakMap]' ||
      tag === '[object WeakSet]' ||
      tag === '[object WeakRef]' ||
      tag === '[object FinalizationRegistry]' ||
      tag === '[object Generator]' ||
      tag === '[object Symbol]' ||
      tag === '[object Function]' ||
      tag === '[object AsyncFunction]' ||
      tag === '[object GeneratorFunction]' ||
      tag === '[object Module]' ||
      tag === '[object SharedArrayBuffer]' ||
      tag === '[object Window]'
    );
  }

  function describeError(v) {
    let name = 'Error';
    let message = '';
    try {
      if (typeof v.name === 'string' && hasOwn(ERROR_NAMES, v.name)) name = v.name;
      if (v.message !== undefined) message = `${v.message}`;
    } catch {
      // A throwing getter: keep the defaults.
    }
    let cause = null;
    if (hasOwn(v, 'cause')) cause = node(v.cause);
    return ['e', name, message, errorStackGet(v), cause];
  }

  function describeWrapper(v) {
    const kinds = [
      ['number', numberValueOf],
      ['string', stringValueOf],
      ['boolean', booleanValueOf],
      ['bigint', bigintValueOf],
    ];
    for (let i = 0; i < kinds.length; i++) {
      try {
        const inner = call(kinds[i][1], v);
        return ['w', kinds[i][0], node(inner)];
      } catch {
        // Not that wrapper.
      }
    }
    return null;
  }

  const root = node(value);
  return jsonStringify({ v: 1, root, refs });
}

// --- decode ------------------------------------------------------------------------------------

function decode(text) {
  const wire = jsonParse(text);
  if (wire === null || typeof wire !== 'object' || wire.v !== 1 || !isArray(wire.refs)) {
    throw new ErrorCtor('Malformed IPC payload');
  }
  const refs = wire.refs;
  const built = new Array(refs.length);
  const done = new Array(refs.length);

  function put(object, key, value) {
    defineProperty(object, key, { value, writable: true, enumerable: true, configurable: true });
  }

  function node(n) {
    if (n === null || typeof n !== 'object') return n;
    switch (n[0]) {
      case 'u':
        return undefined;
      case 'n':
        return n[1] === 'NaN' ? NaN : n[1] === 'Infinity' ? Infinity : n[1] === '-Infinity' ? -Infinity : -0;
      case 'b':
        return BigIntCtor(n[1]);
      case 'r':
        return resolve(n[1]);
      default:
        throw new ErrorCtor('Malformed IPC payload');
    }
  }

  function resolve(i) {
    if (!isInteger(i) || i < 0 || i >= refs.length) throw new ErrorCtor('Malformed IPC payload');
    if (built[i] !== undefined) return built[i];
    const d = refs[i];
    switch (d[0]) {
      case 'o': {
        const object = {};
        built[i] = object;
        for (const [key, value] of d[1]) put(object, key, node(value));
        return object;
      }
      case 'a': {
        const length = d[1];
        if (!isInteger(length) || length < 0 || length > 4294967295) throw new ErrorCtor('Malformed IPC payload');
        const array = new Array(length);
        built[i] = array;
        for (const [key, value] of d[2]) put(array, key, node(value));
        return array;
      }
      case 'd':
        return (built[i] = new DateCtor(node(d[1])));
      case 'x':
        return (built[i] = new RegExpCtor(d[1], d[2]));
      case 'm': {
        const map = new MapCtor();
        built[i] = map;
        for (const [k, v] of d[1]) call(mapSet, map, node(k), node(v));
        return map;
      }
      case 's': {
        const set = new SetCtor();
        built[i] = set;
        for (const v of d[1]) call(setAdd, set, node(v));
        return set;
      }
      case 'w': {
        const inner = node(d[2]);
        const wrapper =
          d[1] === 'bigint' ? Object(inner) : d[1] === 'number' ? new NumberCtor(inner) : d[1] === 'string' ? new StringCtor(inner) : new BooleanCtor(inner);
        return (built[i] = wrapper);
      }
      case 'ab':
        return (built[i] = base64ToBytes(d[1]).buffer);
      case 't': {
        const Type = hasOwn(VIEW_TYPES, d[1]) ? VIEW_TYPES[d[1]] : undefined;
        if (Type === undefined) throw new ErrorCtor('Malformed IPC payload');
        const buffer = node(d[2]);
        return (built[i] = new Type(buffer, d[3], d[4]));
      }
      case 'e': {
        const Type = hasOwn(ERROR_NAMES, d[1]) ? ERROR_NAMES[d[1]] : ErrorCtor;
        const error = new Type(d[2]);
        built[i] = error;
        if (d[3] !== null) defineProperty(error, 'stack', { value: d[3], writable: true, enumerable: false, configurable: true });
        if (d[4] !== null) defineProperty(error, 'cause', { value: node(d[4]), writable: true, enumerable: false, configurable: true });
        return error;
      }
      default:
        throw new ErrorCtor('Malformed IPC payload');
    }
  }

  return node(wire.root);
}

module.exports = { encode, decode };
