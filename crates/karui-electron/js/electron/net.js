'use strict';
// `net.request`, over the fetch ops in their `chromium` mode (karui-js src/ops/fetch.rs). The
// request and response follow Electron 44.8.0's (lib/common/api/net-client-request.ts), and
// `load` its network stack: errors are named `net::ERR_...`, redirects are taken one by one, and
// a body is read only as fast as the app consumes it.

const { requireBuiltin } = require('internal/loader');
const { Readable, Writable } = requireBuiltin('stream');
const { Buffer } = requireBuiltin('buffer');
const url = requireBuiltin('url');
const { BAD_PORTS } = require('internal/web/fetch');
const { app } = require('electron/app');
const { Session, session } = require('electron/session');

const { ops } = internal;

const READ_SIZE = 65536;
const MAX_REDIRECTS = 20;
const REDIRECT_STATUS = [301, 302, 303, 307, 308];
const REDIRECT_MODES = ['follow', 'error', 'manual'];
const TOKEN = /^[!#$%&'*+\-.^_`|~0-9A-Za-z]+$/;
// Headers of which the first value counts; those of others are joined.
const SINGLE_VALUED = new Set([
  'content-type', 'content-length', 'user-agent', 'referer', 'host', 'authorization', 'proxy-authorization',
  'if-modified-since', 'if-unmodified-since', 'from', 'location', 'max-forwards', 'retry-after', 'etag',
  'last-modified', 'server', 'age', 'expires',
]);
// Headers that are the network stack's to set.
const FORBIDDEN = new Set([
  'content-length', 'host', 'trailer', 'te', 'upgrade', 'cookie2', 'keep-alive', 'transfer-encoding',
]);

const netError = (name) => new Error(`net::${name}`);

// `[[name, value]]` as `{ name: [value, ...] }`, sorted by name as Electron's are.
function groupHeaders(pairs) {
  const headers = {};
  for (const name of pairs.map(([n]) => n).sort()) headers[name] = [];
  for (const [name, value] of pairs) headers[name].push(value);
  return headers;
}

function isForbidden(name, value) {
  return FORBIDDEN.has(name) || name.startsWith('proxy-') || (name === 'connection' && /^upgrade$/i.test(value));
}

// Where a redirect leads, or null if that is not a URL. A fragment is kept unless it has its own.
function redirectTarget(location, from) {
  try {
    const target = new URL(Buffer.from(location, 'latin1').toString(), from);
    if (target.hash === '') target.hash = from.hash;
    return target;
  } catch {
    return null;
  }
}

// What a redirect changes in the request's headers.
function redirectHeaders(headers, from, to, methodChanged) {
  // Chromium takes a `Cookie` header the app gave as meant for the first URL only.
  headers.delete('cookie');
  if (methodChanged) for (const name of ['origin', 'content-type', 'content-length']) headers.delete(name);
  if (from.origin === to.origin) return;
  if (headers.has('origin')) headers.set('origin', 'null');
  // Not as Electron 44.8.0, which sends it on: the Fetch standard drops it.
  headers.delete('authorization');
}

// The realm of a Basic challenge among a 401's headers, if there is one.
function basicRealm(headers) {
  for (const value of headers['www-authenticate'] ?? []) {
    const m = /(?:^|,)\s*basic\s+(?:[^,]*,\s*)*?realm=(?:"((?:[^"\\]|\\.)*)"|([^\s,]+))/i.exec(value);
    if (m) return m[2] ?? m[1].replace(/\\(.)/g, '$1');
  }
  return undefined;
}

// Sends a request, `job`: `{ method, url, headers: Map, body, rid, cancelled }`, and tells
// `client` of redirects (`redirect()` returns whether to follow), of a server that asks for a
// login, and of the response. Rejects with what went wrong. `job.rid` is what `cancel` closes.
async function load(job, client) {
  // So that the request has closed before anything can fail, as when another process does this.
  await new Promise(setImmediate);
  if (job.cancelled) return;
  let { method, body } = job;
  let at = new URL(job.url);
  const headers = new Map(job.headers);
  for (const [name, value] of headers) if (isForbidden(name, value)) throw netError('ERR_INVALID_ARGUMENT');
  if (!headers.has('user-agent')) headers.set('user-agent', job.userAgent);
  // A part of an encoded body cannot be decoded.
  if (!headers.has('accept-encoding')) headers.set('accept-encoding', headers.has('range') ? 'identity' : 'gzip, deflate, br');
  if (!headers.has('accept-language')) headers.set('accept-language', app.getLocale());

  // hyper leaves an empty body's length out.
  if (body?.length === 0) headers.set('content-length', '0');

  let redirects = 0;
  for (;;) {
    if (at.port !== '' && BAD_PORTS.has(Number(at.port))) throw netError('ERR_UNSAFE_PORT');
    job.rid = ops.fetchOpen();
    let head;
    try {
      head = await ops.fetchStart({ rid: job.rid, method, url: at.href, headers: [...headers], body, chromium: true });
    } catch (raw) {
      ops.fetchAbort(job.rid);
      throw new Error(raw.message);
    }
    if (job.cancelled) return;
    const received = groupHeaders(head.headers);

    if (REDIRECT_STATUS.includes(head.status) && received.location !== undefined) {
      ops.fetchAbort(job.rid);
      if (redirects++ === MAX_REDIRECTS) throw netError('ERR_TOO_MANY_REDIRECTS');
      const to = redirectTarget(received.location[0], at);
      if (to === null) throw netError('ERR_INVALID_REDIRECT');
      const isPost = method === 'POST' && (head.status === 301 || head.status === 302);
      const becomesGet = isPost || (head.status === 303 && method !== 'HEAD' && method !== 'GET');
      if (becomesGet) [method, body] = ['GET', undefined];
      if (!client.redirect(head.status, method, to.href, received)) return;
      if (to.protocol !== 'http:' && to.protocol !== 'https:') throw netError('ERR_UNSAFE_REDIRECT');
      redirectHeaders(headers, at, to, becomesGet);
      at = to;
      continue;
    }

    const realm = head.status === 401 ? basicRealm(received) : undefined;
    if (realm !== undefined) {
      const port = Number(at.port) || (at.protocol === 'https:' ? 443 : 80);
      const credentials = await client.login({ isProxy: false, scheme: 'basic', host: at.hostname, port, realm });
      if (job.cancelled) return;
      if (credentials) {
        ops.fetchAbort(job.rid);
        headers.set('authorization', `Basic ${Buffer.from(credentials.join(':')).toString('base64')}`);
        continue;
      }
    }
    client.response(head, received);
    return;
  }
}

function cancel(job) {
  job.cancelled = true;
  if (job.rid !== undefined) ops.fetchAbort(job.rid);
}

// Closes the connection of a response that is dropped without being read: electron-updater does
// not read a 404's.
const unread = new FinalizationRegistry((rid) => ops.fetchAbort(rid));

class IncomingMessage extends Readable {
  // `fail(error)` is told when the body breaks off.
  constructor(rid, head, received, fail) {
    super();
    this._rid = rid;
    this._head = head;
    this._received = received;
    this._fail = fail;
    unread.register(this, rid);
  }

  get statusCode() {
    return this._head.status;
  }

  get statusMessage() {
    return this._head.statusText;
  }

  get headers() {
    const headers = {};
    for (const [name, values] of Object.entries(this._received)) {
      if (name === 'set-cookie') headers[name] = values;
      else headers[name] = SINGLE_VALUED.has(name) ? values[0] : values.join(', ');
    }
    return headers;
  }

  // The names are in lower case, not as the server wrote them.
  get rawHeaders() {
    return this._head.headers.flat();
  }

  get httpVersion() {
    return '1.1';
  }

  get httpVersionMajor() {
    return 1;
  }

  get httpVersionMinor() {
    return 1;
  }

  _read() {
    ops.ioRead(this._rid, READ_SIZE).then(
      (bytes) => {
        if (this.destroyed) return;
        if (bytes === null) this.push(null);
        else this.push(Buffer.from(bytes.buffer, bytes.byteOffset, bytes.byteLength));
      },
      (raw) => {
        if (!this.destroyed) this._fail(new Error(raw.message));
      },
    );
  }

  _destroy(err, callback) {
    ops.fetchAbort(this._rid);
    callback(err);
  }
}

function validateHeader(name, value) {
  if (typeof name !== 'string') throw new TypeError('`name` should be a string in setHeader(name, value)');
  if (value === undefined || value === null) throw new Error(`\`value\` required in setHeader("${name}", value)`);
  if (!TOKEN.test(name)) throw new Error(`Invalid header name: '${name}'`);
  if (/[\0\r\n]/.test(value.toString())) throw new Error(`Invalid value for header '${name}': '${value}'`);
}

// The URL of options that give it in parts, as `http.request` takes them.
function urlFromParts({ protocol = 'http:', host, hostname = 'localhost', port, path = '/' }) {
  if (/ /.test(path)) throw new TypeError('Request path contains unescaped characters');
  const { pathname, search, hash } = new URL(path || '/', 'http://localhost');
  const place = host ? { host } : { hostname, port: port || undefined };
  return url.format({ protocol: protocol || 'http:', ...place, pathname, search, hash });
}

function requestSession({ session: given, partition }) {
  if (given) {
    if (!(given instanceof Session)) throw new TypeError('`session` should be an instance of the Session class');
    return given;
  }
  if (!partition) return session.defaultSession;
  if (typeof partition !== 'string') throw new TypeError('`partition` should be a string');
  return session.fromPartition(partition);
}

class ClientRequest extends Writable {
  constructor(options, callback) {
    super({ autoDestroy: true });
    if (callback) this.once('response', callback);
    options = typeof options === 'string' ? { url: new URL(options).href } : { ...options };
    const target = options.url || options.href || urlFromParts(options);
    const redirect = options.redirect || 'follow';
    if (!REDIRECT_MODES.includes(redirect)) throw new Error('redirect mode should be one of follow, error or manual');
    if (options.headers != null && typeof options.headers !== 'object') throw new TypeError('headers must be an object');
    // Lower-case name -> the value as it was given.
    this._headers = new Map();
    for (const [name, value] of Object.entries(options.headers || {})) {
      validateHeader(name, value);
      this._headers.set(name.toLowerCase(), value);
    }
    this._session = requestSession(options);
    const { protocol, href } = new URL(target);
    if (protocol !== 'http:' && protocol !== 'https:') {
      throw new Error('ClientRequest only supports http: and https: protocols');
    }
    this._url = href;
    this._method = (options.method || 'GET').toUpperCase();
    this._redirect = redirect;
    this._chunks = [];
    this._started = false;
    this._aborted = false;
    this._job = null;
    this._response = null;
    // Set while a 'redirect' event of a 'manual' request is emitted.
    this._follow = null;
  }

  setHeader(name, value) {
    if (this._isSent()) throw new Error("Can't set headers after they are sent");
    validateHeader(name, value);
    this._headers.set(name.toLowerCase(), value);
  }

  getHeader(name) {
    if (name == null) throw new Error('`name` is required for getHeader(name)');
    return this._headers.get(name.toLowerCase());
  }

  removeHeader(name) {
    if (name == null) throw new Error('`name` is required for removeHeader(name)');
    if (this._isSent()) throw new Error("Can't remove headers after they are sent");
    this._headers.delete(name.toLowerCase());
  }

  _isSent() {
    return this._started || this._chunks.length > 0;
  }

  // The body is sent whole, once it has ended.
  _write(chunk, encoding, callback) {
    this._chunks.push(chunk);
    callback();
  }

  _final(callback) {
    this._start();
    callback();
  }

  _start() {
    this._started = true;
    const hasBody = this._chunks.length > 0 || !['GET', 'HEAD'].includes(this._method);
    const job = {
      method: this._method,
      url: this._url,
      headers: [...this._headers].map(([name, value]) => [name, value.toString()]),
      body: hasBody ? Buffer.concat(this._chunks) : undefined,
      userAgent: this._session.getUserAgent() || defaultUserAgent(),
      rid: undefined,
      cancelled: false,
    };
    this._job = job;
    load(job, {
      redirect: (...args) => this._onRedirect(...args),
      login: (info) =>
        new Promise((resolve) => {
          const answer = (username, password) => resolve(username === undefined ? null : [username, password ?? '']);
          if (!this._tell('login', info, answer)) answer();
        }),
      response: (head, received) => {
        this._response = new IncomingMessage(job.rid, head, received, (err) => this._fail(err));
        this._tell('response', this._response);
      },
    }).catch((err) => {
      if (!job.cancelled) this._fail(err);
    });
  }

  // Emits an event from inside `load`. What a listener throws is the app's uncaught exception,
  // reported once the events this one led to are out; the request goes on.
  _tell(event, ...args) {
    try {
      return this.emit(event, ...args);
    } catch (err) {
      setImmediate(() => {
        throw err;
      });
      return true;
    }
  }

  // Whether to follow it.
  _onRedirect(status, method, target, headers) {
    if (this._redirect === 'error') {
      this._die(new Error("Attempted to redirect, but redirect policy was 'error'"));
      return false;
    }
    let follow = this._redirect === 'follow';
    this._follow = () => {
      follow = true;
    };
    this._tell('redirect', status, method, target, headers);
    this._follow = null;
    if (!follow && !this._aborted) this._die(new Error('Redirect was cancelled'));
    return follow && !this._aborted;
  }

  // Only during a 'redirect' event.
  followRedirect() {
    if (this._follow === null) throw new Error('followRedirect() called, but was not waiting for a redirect');
    this._follow();
  }

  abort() {
    if (!this._aborted) process.nextTick(() => this.emit('abort'));
    this._aborted = true;
    this._die();
  }

  _fail(err) {
    this._response?.destroy(err);
    this._die(err);
  }

  _die(err) {
    // Once its body is sent, the request is destroyed, and a second `destroy` emits nothing.
    if (this.destroyed && err) this._tell('error', err);
    this.destroy(err);
    if (this._job === null) return;
    cancel(this._job);
    this._response?.destroy(err);
  }
}

function defaultUserAgent() {
  const name = app.getName().replace(/[^!-~]/g, '');
  return `${name}/${app.getVersion()} KarUI/${process.versions.karui} Electron/${process.versions.electron}`;
}

const net = {
  request(options, callback) {
    if (!app.isReady()) throw new Error('net module can only be used after app is ready');
    return new ClientRequest(options, callback);
  },
};

module.exports = { net };
