'use strict';

// Headers (the Fetch Standard's): names are case-insensitive; iteration is sorted by lower-cased
// name with the values of one name joined by ', ', except `set-cookie`, whose values stay
// separate (getSetCookie). A Headers belonging to a fetched Response, Response.error() or
// Response.redirect() is immutable.
//
// For the other web modules:
//   headerList(headers)          - the [lower-cased name, value] pairs in insertion order;
//   setImmutable(headers)        - makes it immutable;
//   fillHeaders(headers, init)   - appends `init` (a Headers, record or iterable of pairs).

const { invalidArgType } = require('internal/errors');

const TOKEN = /^[!#$%&'*+\-.^_`|~0-9A-Za-z]+$/;
// HTTP whitespace at either end of a value is dropped.
const EDGE_WHITESPACE = /^[\t\n\r ]+|[\t\n\r ]+$/g;
// What a value may not contain.
const INVALID_VALUE = /[\0\r\n]/;

let headerList;
let setImmutable;

function normalizeValue(value) {
  return `${value}`.replace(EDGE_WHITESPACE, '');
}

class Headers {
  // [lower-cased name, value] in insertion order.
  #list = [];
  #immutable = false;

  static {
    headerList = (headers) => headers.#list;
    setImmutable = (headers) => {
      headers.#immutable = true;
    };
  }

  constructor(init = undefined) {
    if (init !== undefined && init !== null) fillHeaders(this, init);
    else if (init === null) throw new TypeError("Headers constructor: Expected init to be an object, got null.");
  }

  #check(method, name, value = undefined) {
    name = `${name}`;
    if (!TOKEN.test(name)) throw new TypeError(`Headers.${method}: "${name}" is an invalid header name.`);
    if (value !== undefined && INVALID_VALUE.test(value)) {
      throw new TypeError(`Headers.${method}: "${value}" is an invalid header value.`);
    }
    if (this.#immutable && method !== 'get' && method !== 'has') throw new TypeError('immutable');
    return name.toLowerCase();
  }

  append(name, value) {
    requireArgs('append', arguments.length, 2);
    value = normalizeValue(value);
    const lower = this.#check('append', name, value);
    this.#list.push([lower, value]);
  }

  delete(name) {
    requireArgs('delete', arguments.length, 1);
    const lower = this.#check('delete', name);
    this.#list = this.#list.filter(([n]) => n !== lower);
  }

  get(name) {
    requireArgs('get', arguments.length, 1);
    const lower = this.#check('get', name);
    const values = this.#list.filter(([n]) => n === lower).map(([, v]) => v);
    return values.length === 0 ? null : values.join(', ');
  }

  getSetCookie() {
    return this.#list.filter(([n]) => n === 'set-cookie').map(([, v]) => v);
  }

  has(name) {
    requireArgs('has', arguments.length, 1);
    const lower = this.#check('has', name);
    return this.#list.some(([n]) => n === lower);
  }

  set(name, value) {
    requireArgs('set', arguments.length, 2);
    value = normalizeValue(value);
    const lower = this.#check('set', name, value);
    const index = this.#list.findIndex(([n]) => n === lower);
    if (index === -1) {
      this.#list.push([lower, value]);
      return;
    }
    this.#list[index] = [lower, value];
    this.#list = this.#list.filter(([n], i) => n !== lower || i <= index);
  }

  // The sorted and combined pairs that iteration yields.
  #sorted() {
    const names = [...new Set(this.#list.map(([n]) => n))].sort();
    const out = [];
    for (const name of names) {
      if (name === 'set-cookie') {
        for (const value of this.getSetCookie()) out.push([name, value]);
      } else {
        out.push([name, this.get(name)]);
      }
    }
    return out;
  }

  forEach(callback, thisArg = undefined) {
    if (typeof callback !== 'function') {
      throw new TypeError("Headers.forEach: Expected callback to be a function.");
    }
    for (const [name, value] of this.#sorted()) callback.call(thisArg, value, name, this);
  }

  *entries() {
    yield* this.#sorted();
  }

  *keys() {
    for (const [name] of this.#sorted()) yield name;
  }

  *values() {
    for (const [, value] of this.#sorted()) yield value;
  }

  [Symbol.iterator]() {
    return this.entries();
  }

  get [Symbol.toStringTag]() {
    return 'Headers';
  }

  [Symbol.for('nodejs.util.inspect.custom')](depth, options, inspect) {
    return `Headers ${inspect(Object.fromEntries(this.#sorted()), options)}`;
  }
}

function requireArgs(method, given, needed) {
  if (given < needed) {
    throw new TypeError(
      `Headers.${method}: ${needed} argument${needed === 1 ? '' : 's'} required, but only ${given} present.`,
    );
  }
}

function fillHeaders(headers, init) {
  if (typeof init !== 'object' && typeof init !== 'function') {
    throw invalidArgType('init', 'object', init);
  }
  if (typeof init[Symbol.iterator] === 'function') {
    for (const pair of init) {
      if (typeof pair === 'string' || typeof pair?.[Symbol.iterator] !== 'function') {
        throw new TypeError('Headers constructor: expected name/value pair to be an iterable.');
      }
      const [...kv] = pair;
      if (kv.length !== 2) {
        throw new TypeError(`Headers constructor: expected name/value pair to be length 2, found ${kv.length}.`);
      }
      headers.append(kv[0], kv[1]);
    }
  } else {
    for (const key of Reflect.ownKeys(init)) {
      const desc = Reflect.getOwnPropertyDescriptor(init, key);
      if (desc === undefined || !desc.enumerable) continue;
      if (typeof key === 'symbol') throw new TypeError('Headers constructor: Key is a symbol, which cannot be converted to a ByteString.');
      headers.append(key, init[key]);
    }
  }
}

module.exports = { Headers, headerList, setImmutable, fillHeaders };
