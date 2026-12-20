'use strict';

// FormData (XHR Standard): ordered [name, value] entries, each value a string or a File (a Blob
// appended is wrapped as a File named `blob`, or the given file name).
//
// For body.js:
//   formDataEntries(form)  - the entries themselves;
//   encodeMultipart(form)  - { bytes, boundary }: multipart/form-data as Node's fetch sends it;
//   parseMultipart(bytes, boundary), parseUrlencoded(text) - a FormData read from a body.

const { Blob, File, blobBytes } = require('internal/web/blob');
const { TextEncoder, TextDecoder } = require('internal/web/text');
const { URLSearchParams } = require('internal/web/url');

let formDataEntries;

function requireArgs(method, given, needed) {
  if (given < needed) {
    throw new TypeError(
      `FormData.${method}: ${needed} argument${needed === 1 ? '' : 's'} required, but only ${given} present.`,
    );
  }
}

function entryValue(value, filename) {
  if (!(value instanceof Blob)) return `${value}`;
  if (value instanceof File && filename === undefined) return value;
  const name = filename !== undefined ? `${filename}` : value instanceof File ? value.name : 'blob';
  const options = { type: value.type };
  if (value instanceof File) options.lastModified = value.lastModified;
  return new File([value], name, options);
}

class FormData {
  #entries = [];

  static {
    formDataEntries = (form) => form.#entries;
  }

  constructor(form = undefined) {
    if (form !== undefined) {
      throw new TypeError("FormData constructor: Argument 1 could not be converted to: undefined.");
    }
  }

  append(name, value, filename = undefined) {
    requireArgs('append', arguments.length, 2);
    if (arguments.length === 3 && !(value instanceof Blob)) {
      throw new TypeError("FormData.append: Failed to execute 'append' on 'FormData': parameter 2 is not of type 'Blob'");
    }
    this.#entries.push([`${name}`, entryValue(value, filename)]);
  }

  delete(name) {
    requireArgs('delete', arguments.length, 1);
    name = `${name}`;
    this.#entries = this.#entries.filter(([n]) => n !== name);
  }

  get(name) {
    requireArgs('get', arguments.length, 1);
    name = `${name}`;
    const entry = this.#entries.find(([n]) => n === name);
    return entry === undefined ? null : entry[1];
  }

  getAll(name) {
    requireArgs('getAll', arguments.length, 1);
    name = `${name}`;
    return this.#entries.filter(([n]) => n === name).map(([, v]) => v);
  }

  has(name) {
    requireArgs('has', arguments.length, 1);
    name = `${name}`;
    return this.#entries.some(([n]) => n === name);
  }

  set(name, value, filename = undefined) {
    requireArgs('set', arguments.length, 2);
    if (arguments.length === 3 && !(value instanceof Blob)) {
      throw new TypeError("FormData.set: Failed to execute 'set' on 'FormData': parameter 2 is not of type 'Blob'");
    }
    name = `${name}`;
    const entry = [name, entryValue(value, filename)];
    const index = this.#entries.findIndex(([n]) => n === name);
    if (index === -1) {
      this.#entries.push(entry);
      return;
    }
    this.#entries[index] = entry;
    this.#entries = this.#entries.filter(([n], i) => n !== name || i <= index);
  }

  forEach(callback, thisArg = undefined) {
    if (typeof callback !== 'function') {
      throw new TypeError("FormData.forEach: Expected callback to be a function.");
    }
    for (const [name, value] of [...this.#entries]) callback.call(thisArg, value, name, this);
  }

  *entries() {
    yield* this.#entries.map(([n, v]) => [n, v]);
  }

  *keys() {
    for (const [name] of this.#entries) yield name;
  }

  *values() {
    for (const [, value] of this.#entries) yield value;
  }

  [Symbol.iterator]() {
    return this.entries();
  }

  get [Symbol.toStringTag]() {
    return 'FormData';
  }
}

// Names and file names escape \n, \r and " as Node's fetch does.
function escapeName(name) {
  return name.replace(/\n/g, '%0A').replace(/\r/g, '%0D').replace(/"/g, '%22');
}

function encodeMultipart(form) {
  const encoder = new TextEncoder();
  const random = `${Math.floor(Math.random() * 1e11)}`.padStart(11, '0');
  const boundary = `----formdata-rustron-0${random}`;
  const chunks = [];
  for (const [name, value] of formDataEntries(form)) {
    let head = `--${boundary}\r\nContent-Disposition: form-data; name="${escapeName(name)}"`;
    if (typeof value === 'string') {
      chunks.push(encoder.encode(`${head}\r\n\r\n${value.replace(/\r(?!\n)|(?<!\r)\n/g, '\r\n')}\r\n`));
    } else {
      head += `; filename="${escapeName(value.name)}"\r\nContent-Type: ${value.type || 'application/octet-stream'}\r\n\r\n`;
      chunks.push(encoder.encode(head), blobBytes(value), encoder.encode('\r\n'));
    }
  }
  chunks.push(encoder.encode(`--${boundary}--\r\n`));
  const bytes = new Uint8Array(chunks.reduce((n, c) => n + c.length, 0));
  let at = 0;
  for (const chunk of chunks) {
    bytes.set(chunk, at);
    at += chunk.length;
  }
  return { bytes, boundary };
}

function latin1(bytes) {
  let text = '';
  for (let i = 0; i < bytes.length; i += 8192) text += String.fromCharCode(...bytes.subarray(i, i + 8192));
  return text;
}

function fromLatin1(text) {
  const bytes = new Uint8Array(text.length);
  for (let i = 0; i < text.length; i++) bytes[i] = text.charCodeAt(i);
  return bytes;
}

const kBadForm = 'Failed to parse body as FormData.';

// multipart/form-data, worked on as a byte-per-character string.
function parseMultipart(bytes, boundary) {
  const form = new FormData();
  const text = latin1(bytes);
  const delimiter = `--${boundary}`;
  let at = text.indexOf(delimiter);
  if (at === -1) throw new TypeError(kBadForm);
  const decoder = new TextDecoder();
  for (;;) {
    at += delimiter.length;
    if (text.startsWith('--', at)) break;
    if (!text.startsWith('\r\n', at)) throw new TypeError(kBadForm);
    at += 2;
    const headEnd = text.indexOf('\r\n\r\n', at);
    if (headEnd === -1) throw new TypeError(kBadForm);
    const next = text.indexOf(`\r\n${delimiter}`, headEnd + 4);
    if (next === -1) throw new TypeError(kBadForm);
    let name;
    let filename;
    let type = '';
    for (const line of text.slice(at, headEnd).split('\r\n')) {
      const colon = line.indexOf(':');
      const key = line.slice(0, colon).trim().toLowerCase();
      const value = line.slice(colon + 1).trim();
      if (key === 'content-disposition') {
        name = /(?:^|;)\s*name="([^"]*)"/i.exec(value)?.[1];
        filename = /;\s*filename="([^"]*)"/i.exec(value)?.[1];
      } else if (key === 'content-type') {
        type = value;
      }
    }
    if (name === undefined) throw new TypeError(kBadForm);
    name = decoder.decode(fromLatin1(name));
    const body = fromLatin1(text.slice(headEnd + 4, next));
    if (filename === undefined) {
      form.append(name, decoder.decode(body));
    } else {
      form.append(name, new File([body], decoder.decode(fromLatin1(filename)), { type }));
    }
    at = next + 2;
  }
  return form;
}

function parseUrlencoded(text) {
  const form = new FormData();
  for (const [name, value] of new URLSearchParams(text)) form.append(name, value);
  return form;
}

module.exports = { FormData, formDataEntries, encodeMultipart, parseMultipart, parseUrlencoded };
