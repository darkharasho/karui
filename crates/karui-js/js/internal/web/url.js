'use strict';

// URL and URLSearchParams (the WHATWG URL Standard) on the url ops (src/ops/url.rs, the Rust
// `url` crate). A URL keeps its parts as the ops return them; a URL's `searchParams` and the URL
// update each other.

const { ops } = internal;
const { coded, invalidArgType } = require('internal/errors');

function invalidUrl(input, base) {
  const err = coded(TypeError, 'ERR_INVALID_URL', 'Invalid URL');
  err.input = input;
  if (base !== undefined) err.base = base;
  return err;
}

function parse(input, base) {
  return ops.urlParse(input, base === undefined ? undefined : `${base}`);
}

// Set by URLSearchParams: replaces a linked object's list from the URL's new query.
let setParamsQuery;
// Set by URL: sets the query of a URL from its URLSearchParams ('' for none).
let setUrlQuery;

const kInspect = Symbol.for('nodejs.util.inspect.custom');

class URL {
  #parts;
  #searchParams = null;

  constructor(input, base = undefined) {
    if (arguments.length === 0) throw coded(TypeError, 'ERR_MISSING_ARGS', 'The "url" argument must be specified');
    input = `${input}`;
    const parts = parse(input, base);
    if (parts === null) throw invalidUrl(input, base === undefined ? undefined : `${base}`);
    this.#parts = parts;
  }

  static canParse(input, base = undefined) {
    return parse(`${input}`, base) !== null;
  }

  static parse(input, base = undefined) {
    return URL.canParse(input, base) ? new URL(input, base) : null;
  }

  static {
    setUrlQuery = (url, query) => url.#set('search', query);
  }

  #set(part, value) {
    const parts = ops.urlSet(this.#parts.href, part, `${value}`);
    if (parts === null) throw invalidUrl(`${value}`);
    const queryChanged = parts.search !== this.#parts.search;
    this.#parts = parts;
    if (queryChanged && this.#searchParams !== null) setParamsQuery(this.#searchParams, parts.search);
  }

  get href() {
    return this.#parts.href;
  }

  set href(value) {
    this.#set('href', value);
  }

  get origin() {
    return this.#parts.origin;
  }

  get protocol() {
    return this.#parts.protocol;
  }

  set protocol(value) {
    this.#set('protocol', value);
  }

  get username() {
    return this.#parts.username;
  }

  set username(value) {
    this.#set('username', value);
  }

  get password() {
    return this.#parts.password;
  }

  set password(value) {
    this.#set('password', value);
  }

  get host() {
    return this.#parts.host;
  }

  set host(value) {
    this.#set('host', value);
  }

  get hostname() {
    return this.#parts.hostname;
  }

  set hostname(value) {
    this.#set('hostname', value);
  }

  get port() {
    return this.#parts.port;
  }

  set port(value) {
    this.#set('port', value);
  }

  get pathname() {
    return this.#parts.pathname;
  }

  set pathname(value) {
    this.#set('pathname', value);
  }

  get search() {
    return this.#parts.search;
  }

  set search(value) {
    this.#set('search', value);
  }

  get searchParams() {
    if (this.#searchParams === null) {
      this.#searchParams = new URLSearchParams(this.#parts.search);
      linkParams(this.#searchParams, this);
    }
    return this.#searchParams;
  }

  get hash() {
    return this.#parts.hash;
  }

  set hash(value) {
    this.#set('hash', value);
  }

  toString() {
    return this.#parts.href;
  }

  toJSON() {
    return this.#parts.href;
  }

  get [Symbol.toStringTag]() {
    return 'URL';
  }

  // Node's util.inspect output: `URL { href: ..., ..., hash: ... }`.
  [kInspect](depth, opts, inspect) {
    if (typeof depth === 'number' && depth < 0) return this;
    const constructor = constructorOf(this) || URL;
    const obj = { __proto__: { constructor } };
    for (const key of ['href', 'origin', 'protocol', 'username', 'password', 'host', 'hostname', 'port', 'pathname', 'search', 'searchParams', 'hash']) {
      obj[key] = this[key];
    }
    return `${constructor.name} ${inspect(obj, opts)}`;
  }
}

// Set by URLSearchParams: makes `params` update `url` when it changes.
let linkParams;

const kIteratorKinds = ['keys', 'values', 'entries'];

class URLSearchParams {
  // [name, value] pairs, in order.
  #list = [];
  #url = null;

  static {
    setParamsQuery = (params, query) => {
      params.#list = ops.urlSearchParse(query.startsWith('?') ? query.slice(1) : query);
    };
    linkParams = (params, url) => {
      params.#url = url;
    };
  }

  constructor(init = undefined) {
    if (init === undefined || init === null) return;
    if (typeof init === 'object' || typeof init === 'function') {
      if (typeof init[Symbol.iterator] === 'function') {
        for (const pair of init) {
          if ((typeof pair !== 'object' && typeof pair !== 'function') || pair === null || typeof pair[Symbol.iterator] !== 'function') {
            throw invalidArgType('query pair', 'iterable', pair);
          }
          const entry = [...pair];
          if (entry.length !== 2) {
            throw coded(TypeError, 'ERR_INVALID_TUPLE', 'Each query pair must be an iterable [name, value] tuple');
          }
          this.#list.push([`${entry[0]}`, `${entry[1]}`]);
        }
      } else {
        for (const key of Reflect.ownKeys(init)) {
          if (typeof key === 'string' && Object.prototype.propertyIsEnumerable.call(init, key)) {
            this.#list.push([key, `${init[key]}`]);
          }
        }
      }
      return;
    }
    const query = `${init}`;
    this.#list = ops.urlSearchParse(query.startsWith('?') ? query.slice(1) : query);
  }

  #update() {
    if (this.#url !== null) setUrlQuery(this.#url, this.toString());
  }

  get size() {
    return this.#list.length;
  }

  append(name, value) {
    this.#list.push([`${name}`, `${value}`]);
    this.#update();
  }

  delete(name, value = undefined) {
    name = `${name}`;
    if (value === undefined) this.#list = this.#list.filter(([n]) => n !== name);
    else {
      value = `${value}`;
      this.#list = this.#list.filter(([n, v]) => n !== name || v !== value);
    }
    this.#update();
  }

  get(name) {
    name = `${name}`;
    const found = this.#list.find(([n]) => n === name);
    return found === undefined ? null : found[1];
  }

  getAll(name) {
    name = `${name}`;
    return this.#list.filter(([n]) => n === name).map(([, v]) => v);
  }

  has(name, value = undefined) {
    name = `${name}`;
    if (value === undefined) return this.#list.some(([n]) => n === name);
    value = `${value}`;
    return this.#list.some(([n, v]) => n === name && v === value);
  }

  set(name, value) {
    name = `${name}`;
    value = `${value}`;
    const i = this.#list.findIndex(([n]) => n === name);
    if (i < 0) {
      this.#list.push([name, value]);
    } else {
      this.#list[i][1] = value;
      this.#list = this.#list.filter(([n], j) => j <= i || n !== name);
    }
    this.#update();
  }

  // A stable sort by name, comparing UTF-16 code units.
  sort() {
    this.#list = this.#list
      .map((pair, i) => [pair, i])
      .sort(([a, i], [b, j]) => (a[0] < b[0] ? -1 : a[0] > b[0] ? 1 : i - j))
      .map(([pair]) => pair);
    this.#update();
  }

  forEach(callback, thisArg = undefined) {
    if (typeof callback !== 'function') throw invalidArgType('callback', 'function', callback);
    for (let i = 0; i < this.#list.length; i++) {
      const [name, value] = this.#list[i];
      Reflect.apply(callback, thisArg, [value, name, this]);
    }
  }

  // Iterators see changes made while they run, as the standard's do.
  *#iterate(kind) {
    for (let i = 0; i < this.#list.length; i++) {
      const [name, value] = this.#list[i];
      yield kind === 'keys' ? name : kind === 'values' ? value : [name, value];
    }
  }

  keys() {
    return this.#iterate(kIteratorKinds[0]);
  }

  values() {
    return this.#iterate(kIteratorKinds[1]);
  }

  entries() {
    return this.#iterate(kIteratorKinds[2]);
  }

  [Symbol.iterator]() {
    return this.entries();
  }

  toString() {
    return ops.urlSearchSerialize(this.#list);
  }

  get [Symbol.toStringTag]() {
    return 'URLSearchParams';
  }

  // Node's util.inspect output: `URLSearchParams { 'a' => '1', 'b' => '2' }`.
  [kInspect](recurseTimes, ctx, inspect) {
    if (typeof recurseTimes === 'number' && recurseTimes < 0) return ctx.stylize('[Object]', 'special');
    const separator = ', ';
    const innerOpts = { ...ctx };
    if (recurseTimes !== null) innerOpts.depth = recurseTimes - 1;
    const output = this.#list.map(([name, value]) => `${inspect(name, innerOpts)} => ${inspect(value, innerOpts)}`);
    let length = -separator.length;
    for (const entry of output) length += entry.replace(/\u001b\[\d\d?m/g, '').length + separator.length;
    if (length > ctx.breakLength) return `${this.constructor.name} {\n  ${output.join(',\n  ')} }`;
    if (output.length) return `${this.constructor.name} { ${output.join(separator)} }`;
    return `${this.constructor.name} {}`;
  }
}

// The nearest named constructor on the prototype chain (Node's getConstructorOf).
function constructorOf(obj) {
  while (obj) {
    const descriptor = Object.getOwnPropertyDescriptor(obj, 'constructor');
    if (descriptor !== undefined && typeof descriptor.value === 'function' && descriptor.value.name !== '') return descriptor.value;
    obj = Object.getPrototypeOf(obj);
  }
  return null;
}

module.exports = { URL, URLSearchParams };
