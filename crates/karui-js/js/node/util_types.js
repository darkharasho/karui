'use strict';

// node:util/types (also `util.types`): what kind of built-in object a value is, from its internal
// slots (ops.builtinClass, src/engine/host.rs, and brand-checking getters) rather than its
// prototype, as Node's checks do. Loaded by internal/util/inspect.js too, so it only requires
// internal modules.
//
// isProxy and isExternal are always false: SpiderMonkey does not expose either to us.

const { ops, primordials } = internal;
const {
  ObjectGetPrototypeOf,
  ObjectPrototypeToString,
  ReflectApply,
  TypedArrayPrototypeGetSymbolToStringTag,
} = primordials;

const builtinClass = (value) => ops.builtinClass(value);

function isObjectLike(value) {
  return value !== null && (typeof value === 'object' || typeof value === 'function');
}

// True if `fn` (a getter or method of a built-in) accepts `value` as `this`.
function brand(fn, value, ...args) {
  if (!isObjectLike(value)) return false;
  try {
    ReflectApply(fn, value, args);
    return true;
  } catch {
    return false;
  }
}

const dataViewByteLength = Object.getOwnPropertyDescriptor(DataView.prototype, 'byteLength').get;
const weakMapHas = WeakMap.prototype.has;
const symbolValueOf = Symbol.prototype.valueOf;
const weakSetHas = WeakSet.prototype.has;

function classIs(name) {
  return (value) => isObjectLike(value) && builtinClass(value) === name;
}

const isDate = classIs('Date');
const isRegExp = classIs('RegExp');
const isMap = classIs('Map');
const isSet = classIs('Set');
const isPromise = classIs('Promise');
const isMapIterator = classIs('MapIterator');
const isSetIterator = classIs('SetIterator');
const isArgumentsObject = classIs('Arguments');
const isNativeError = classIs('Error');
const isArrayBuffer = classIs('ArrayBuffer');
const isSharedArrayBuffer = classIs('SharedArrayBuffer');
const isNumberObject = classIs('Number');
const isStringObject = classIs('String');
const isBooleanObject = classIs('Boolean');
const isBigIntObject = classIs('BigInt');

function isAnyArrayBuffer(value) {
  return isArrayBuffer(value) || isSharedArrayBuffer(value);
}

function isSymbolObject(value) {
  return typeof value === 'object' && brand(symbolValueOf, value);
}

function isBoxedPrimitive(value) {
  return isNumberObject(value) || isStringObject(value) || isBooleanObject(value) || isBigIntObject(value) || isSymbolObject(value);
}

function isTypedArray(value) {
  return isObjectLike(value) && TypedArrayPrototypeGetSymbolToStringTag(value) !== undefined;
}

function typedArrayIs(name) {
  return (value) => isObjectLike(value) && TypedArrayPrototypeGetSymbolToStringTag(value) === name;
}

function isDataView(value) {
  return brand(dataViewByteLength, value);
}

function isArrayBufferView(value) {
  return isTypedArray(value) || isDataView(value);
}

function isWeakMap(value) {
  return brand(weakMapHas, value, {});
}

function isWeakSet(value) {
  return brand(weakSetHas, value, {});
}

// Function kinds, from the function's prototype chain.
const AsyncFunctionPrototype = ObjectGetPrototypeOf(async function () {});
const GeneratorFunctionPrototype = ObjectGetPrototypeOf(function* () {});
const AsyncGeneratorFunctionPrototype = ObjectGetPrototypeOf(async function* () {});
const GeneratorPrototype = ObjectGetPrototypeOf(GeneratorFunctionPrototype.prototype);
const AsyncGeneratorPrototype = ObjectGetPrototypeOf(AsyncGeneratorFunctionPrototype.prototype);

function isAsyncFunction(value) {
  if (typeof value !== 'function') return false;
  const proto = ObjectGetPrototypeOf(value);
  return proto === AsyncFunctionPrototype || proto === AsyncGeneratorFunctionPrototype;
}

function isGeneratorFunction(value) {
  if (typeof value !== 'function') return false;
  const proto = ObjectGetPrototypeOf(value);
  return proto === GeneratorFunctionPrototype || proto === AsyncGeneratorFunctionPrototype;
}

function isGeneratorObject(value) {
  if (!isObjectLike(value)) return false;
  const tag = ObjectPrototypeToString(value);
  if (tag !== '[object Generator]' && tag !== '[object AsyncGenerator]') return false;
  let proto = ObjectGetPrototypeOf(value);
  while (proto !== null) {
    if (proto === GeneratorPrototype || proto === AsyncGeneratorPrototype) return true;
    proto = ObjectGetPrototypeOf(proto);
  }
  return false;
}

function isModuleNamespaceObject(value) {
  return isObjectLike(value) && ObjectGetPrototypeOf(value) === null && ObjectPrototypeToString(value) === '[object Module]' &&
    Object.getOwnPropertyDescriptor(value, Symbol.toStringTag)?.writable === false;
}

const isUint8Array = typedArrayIs('Uint8Array');

module.exports = {
  isAnyArrayBuffer,
  isArgumentsObject,
  isArrayBuffer,
  isArrayBufferView,
  isAsyncFunction,
  isBigInt64Array: typedArrayIs('BigInt64Array'),
  isBigIntObject,
  isBigUint64Array: typedArrayIs('BigUint64Array'),
  isBooleanObject,
  isBoxedPrimitive,
  isDataView,
  isDate,
  isExternal: () => false,
  isFloat16Array: typedArrayIs('Float16Array'),
  isFloat32Array: typedArrayIs('Float32Array'),
  isFloat64Array: typedArrayIs('Float64Array'),
  isGeneratorFunction,
  isGeneratorObject,
  isInt8Array: typedArrayIs('Int8Array'),
  isInt16Array: typedArrayIs('Int16Array'),
  isInt32Array: typedArrayIs('Int32Array'),
  isMap,
  isMapIterator,
  isModuleNamespaceObject,
  isNativeError,
  isNumberObject,
  isPromise,
  isProxy: () => false,
  isRegExp,
  isSet,
  isSetIterator,
  isSharedArrayBuffer,
  isStringObject,
  isSymbolObject,
  isTypedArray,
  isUint8Array,
  isUint8ClampedArray: typedArrayIs('Uint8ClampedArray'),
  isUint16Array: typedArrayIs('Uint16Array'),
  isUint32Array: typedArrayIs('Uint32Array'),
  isWeakMap,
  isWeakSet,
};
