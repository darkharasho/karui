'use strict';

// node:http for rustron, following Node v24.22.3's behaviour: the server side only, on hyper (the
// ops of src/ops/http.rs). An http.Server is a net.Server whose connections live in Rust: it takes
// requests rather than sockets. An IncomingMessage is a Readable over the request body's io.rs
// stream. A ServerResponse buffers what is written and sends it, with its head, on end(). Not
// here: the client (http.request, http.get, Agent; fetch is the client), listening on a local
// socket, 'connection' and 'upgrade' events, trailers, 100-continue, timeouts and streamed
// responses.

const { ops } = internal;
const net = require('net');
const Stream = require('stream');
const { Readable } = Stream;
const { Buffer } = require('buffer');
const { codes, errnoException } = require('internal/errors');
const { readFromRid, closeRid } = require('internal/stream_rid');
const { callable, kRid, kListen, kStart, kRefHandle, kCloseHandle } = require('internal/net');
const { validateObject } = require('internal/validators');

const kBodyRid = Symbol('kBodyRid');
const kDraining = Symbol('kDraining');
const kKeepAlive = Symbol('kKeepAlive');
const kKeepAliveBuffer = Symbol('kKeepAliveBuffer');
const kHeaders = Symbol('kHeaders');
const kChunks = Symbol('kChunks');
const kHeadersSent = Symbol('kHeadersSent');

// --- IncomingMessage --------------------------------------------------------------------------

// Headers of which Node keeps only the first.
const kSingleValued = new Set([
  'age', 'authorization', 'content-length', 'content-type', 'etag', 'expires', 'from', 'host',
  'if-modified-since', 'if-unmodified-since', 'last-modified', 'location', 'max-forwards',
  'proxy-authorization', 'referer', 'retry-after', 'server', 'user-agent',
]);

class IncomingMessage extends Readable {
  constructor(request) {
    super();
    this[kBodyRid] = request.bodyRid;
    this.method = request.method;
    this.url = request.url;
    this.httpVersion = '1.1';
    this.httpVersionMajor = 1;
    this.httpVersionMinor = 1;
    this.headers = {};
    this.rawHeaders = [];
    for (const [name, value] of request.headers) {
      this.rawHeaders.push(name, value);
      const existing = this.headers[name];
      if (existing === undefined) {
        this.headers[name] = name === 'set-cookie' ? [value] : value;
      } else if (name === 'set-cookie') {
        existing.push(value);
      } else if (name === 'cookie') {
        this.headers[name] = `${existing}; ${value}`;
      } else if (!kSingleValued.has(name)) {
        this.headers[name] = `${existing}, ${value}`;
      }
    }
    this.trailers = {};
    this.rawTrailers = [];
    this.complete = false;
    this.aborted = false;
    this.socket = null;
    this.statusCode = null;
    this.statusMessage = null;
    this.once('end', () => {
      this.complete = true;
    });
  }

  _read() {
    readFromRid(this, this[kBodyRid]);
  }

  _destroy(err, callback) {
    closeRid(this, this[kBodyRid]);
    callback(err);
  }

  setTimeout(msecs, callback) {
    if (callback) this.once('timeout', callback);
    return this;
  }
}

// --- ServerResponse ---------------------------------------------------------------------------

const kTokenRe = /^[\^_`a-zA-Z\-0-9!#$%&'*+.|~]+$/;
const kInvalidValueRe = /[^\t\x20-\x7e\x80-\xff]/;

function validateHeader(name, value) {
  if (typeof name !== 'string' || !kTokenRe.test(name)) {
    const err = new TypeError(`Header name must be a valid HTTP token ["${name}"]`);
    err.code = 'ERR_INVALID_HTTP_TOKEN';
    throw err;
  }
  if (value === undefined) {
    const err = new TypeError(`Invalid value "${value}" for header "${name}"`);
    err.code = 'ERR_HTTP_INVALID_HEADER_VALUE';
    throw err;
  }
  const values = Array.isArray(value) ? value : [value];
  for (const v of values) {
    if (kInvalidValueRe.test(String(v))) {
      const err = new TypeError(`Invalid character in header content ["${name}"]`);
      err.code = 'ERR_INVALID_CHAR';
      throw err;
    }
  }
}

class ServerResponse extends Stream {
  constructor(req, rid) {
    super();
    this.req = req;
    this[kRid] = rid;
    this[kHeaders] = new Map();
    this[kChunks] = [];
    this[kHeadersSent] = false;
    this.statusCode = 200;
    this.statusMessage = undefined;
    this.sendDate = true;
    this.writable = true;
    this.writableEnded = false;
    this.writableFinished = false;
    this.finished = false;
    this.socket = null;
  }

  get headersSent() {
    return this[kHeadersSent];
  }

  setHeader(name, value) {
    if (this[kHeadersSent]) throw new codes.ERR_HTTP_HEADERS_SENT('set');
    validateHeader(name, value);
    this[kHeaders].set(name.toLowerCase(), [name, value]);
    return this;
  }

  appendHeader(name, value) {
    if (this[kHeadersSent]) throw new codes.ERR_HTTP_HEADERS_SENT('append');
    validateHeader(name, value);
    const key = name.toLowerCase();
    const existing = this[kHeaders].get(key);
    if (existing === undefined) {
      this[kHeaders].set(key, [name, value]);
    } else {
      const before = Array.isArray(existing[1]) ? existing[1] : [existing[1]];
      existing[1] = before.concat(value);
    }
    return this;
  }

  getHeader(name) {
    const entry = this[kHeaders].get(String(name).toLowerCase());
    return entry === undefined ? undefined : entry[1];
  }

  getHeaders() {
    const headers = { __proto__: null };
    for (const [key, [, value]] of this[kHeaders]) headers[key] = value;
    return headers;
  }

  getHeaderNames() {
    return [...this[kHeaders].keys()];
  }

  getRawHeaderNames() {
    return [...this[kHeaders].values()].map(([name]) => name);
  }

  hasHeader(name) {
    return this[kHeaders].has(String(name).toLowerCase());
  }

  removeHeader(name) {
    if (this[kHeadersSent]) throw new codes.ERR_HTTP_HEADERS_SENT('remove');
    this[kHeaders].delete(String(name).toLowerCase());
  }

  writeHead(statusCode, reason, obj) {
    if (this[kHeadersSent]) throw new codes.ERR_HTTP_HEADERS_SENT('write');
    const original = statusCode;
    statusCode |= 0;
    if (statusCode < 100 || statusCode > 999) {
      throw new codes.ERR_HTTP_INVALID_STATUS_CODE(original);
    }
    if (typeof reason === 'string') {
      this.statusMessage = reason;
    } else {
      obj = reason;
    }
    this.statusCode = statusCode;
    if (Array.isArray(obj)) {
      if (obj.length > 0 && Array.isArray(obj[0])) {
        for (const [name, value] of obj) this.appendHeader(name, value);
      } else {
        for (let i = 0; i + 1 < obj.length; i += 2) this.appendHeader(obj[i], obj[i + 1]);
      }
    } else if (obj) {
      for (const name of Object.keys(obj)) {
        if (obj[name] !== undefined) this.setHeader(name, obj[name]);
      }
    }
    this[kHeadersSent] = true;
    return this;
  }

  write(chunk, encoding, callback) {
    if (typeof encoding === 'function') {
      callback = encoding;
      encoding = undefined;
    }
    if (this.writableEnded) {
      const err = new codes.ERR_STREAM_WRITE_AFTER_END();
      process.nextTick(() => {
        if (callback) callback(err);
        this.emit('error', err);
      });
      return false;
    }
    if (!this[kHeadersSent]) this.writeHead(this.statusCode, this.statusMessage);
    this.#add(chunk, encoding);
    if (callback) process.nextTick(callback);
    return true;
  }

  #add(chunk, encoding) {
    if (chunk === undefined || chunk === null) return;
    if (typeof chunk === 'string') {
      this[kChunks].push(Buffer.from(chunk, encoding));
    } else if (chunk instanceof Uint8Array) {
      this[kChunks].push(chunk);
    } else {
      throw new codes.ERR_INVALID_ARG_TYPE('chunk', ['string', 'Buffer', 'Uint8Array'], chunk);
    }
  }

  end(chunk, encoding, callback) {
    if (typeof chunk === 'function') {
      callback = chunk;
      chunk = undefined;
    } else if (typeof encoding === 'function') {
      callback = encoding;
      encoding = undefined;
    }
    if (this.writableEnded) {
      if (callback) process.nextTick(callback);
      return this;
    }
    if (!this[kHeadersSent]) this.writeHead(this.statusCode, this.statusMessage);
    this.#add(chunk, encoding);
    const headers = [];
    for (const [name, value] of this[kHeaders].values()) {
      for (const v of Array.isArray(value) ? value : [value]) headers.push([name, String(v)]);
    }
    ops.httpRespond(this[kRid], this.statusCode, headers, ...this[kChunks]);
    this[kChunks] = [];
    this.writable = false;
    this.writableEnded = true;
    this.finished = true;
    // A body nobody reads is discarded, as Node dumps it.
    const req = this.req;
    if (req.readableFlowing === null && !req.readableEnded) req.resume();
    process.nextTick(() => {
      this.writableFinished = true;
      if (callback) callback();
      this.emit('finish');
      this.emit('close');
    });
    return this;
  }

  setTimeout(msecs, callback) {
    if (callback) this.once('timeout', callback);
    return this;
  }
}

// --- Server -----------------------------------------------------------------------------------

class Server extends net.Server {
  constructor(options = undefined, requestListener = undefined) {
    if (typeof options === 'function') {
      requestListener = options;
      options = {};
    } else if (options == null) {
      options = {};
    } else {
      validateObject(options, 'options');
    }
    super(options);
    if (requestListener) this.on('request', requestListener);
    this[kDraining] = 0;
    this[kKeepAlive] = 5000;
    this[kKeepAliveBuffer] = 1000;
  }

  // An idle keep-alive connection is closed keepAliveTimeout + keepAliveTimeoutBuffer ms after
  // its last response; 0 (or any falsy keepAliveTimeout) means never, as in Node.
  get keepAliveTimeout() {
    return this[kKeepAlive];
  }

  set keepAliveTimeout(value) {
    this[kKeepAlive] = value;
    this._syncKeepAlive();
  }

  get keepAliveTimeoutBuffer() {
    return this[kKeepAliveBuffer];
  }

  set keepAliveTimeoutBuffer(value) {
    this[kKeepAliveBuffer] = value;
    this._syncKeepAlive();
  }

  _syncKeepAlive() {
    const rid = this[kRid];
    if (rid === undefined) return;
    const timeout = Number(this[kKeepAlive]);
    const ms = timeout ? timeout + (Number(this[kKeepAliveBuffer]) || 0) : 0;
    ops.httpKeepAlive(rid, Number.isFinite(ms) && ms > 0 ? ms : 0);
  }

  [kListen](target) {
    if (target.kind !== 'tcp') {
      throw new Error('rustron: an http server listens on TCP only');
    }
    return ops.httpListen(target);
  }

  [kRefHandle](rid, refed) {
    ops.httpRef(rid, refed);
  }

  // Ends idle connections; the others end after their response. 'close' waits for them all.
  [kCloseHandle](rid) {
    this[kDraining]++;
    ops.httpClose(rid).then(() => {
      this[kDraining]--;
      this._emitCloseIfDrained();
    });
  }

  // Takes requests until the server is closed and drained. Each 'request' is emitted on a tick of
  // its own, so a listener that throws is an uncaught exception, as in Node.
  [kStart]() {
    const rid = this[kRid];
    this._syncKeepAlive();
    const next = () => {
      ops.httpNextRequest(rid).then(
        (request) => {
          if (request === null) return;
          next();
          const req = new IncomingMessage(request);
          const res = new ServerResponse(req, request.rid);
          process.nextTick(() => this.emit('request', req, res));
        },
        (raw) => this.emit('error', errnoException(raw, 'accept')),
      );
    };
    next();
  }

  _emitCloseIfDrained() {
    if (this.listening || this[kDraining] > 0) return;
    process.nextTick(() => this.emit('close'));
  }

  // Connections already end when the server closes: idle ones at once, others after their
  // response.
  closeAllConnections() {}

  closeIdleConnections() {}

  setTimeout(msecs, callback) {
    if (callback) this.on('timeout', callback);
    return this;
  }
}

function createServer(options, requestListener) {
  return new Server(options, requestListener);
}

module.exports = {
  Server: callable(Server),
  IncomingMessage,
  ServerResponse,
  createServer,
};
