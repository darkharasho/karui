'use strict';

// fetch, Request and Response (the Fetch Standard's, as Node's undici has them), over the fetch
// ops (src/ops/fetch.rs):
//
// - `fetch` sends the request with `ops.fetchStart` and resolves with a Response once its head
//   arrives; its body is a byte ReadableStream that pulls with `ops.ioRead(rid, n)`;
// - HTTP errors resolve normally (`ok === false`); network failures reject with
//   `TypeError('fetch failed')` whose `cause` is the system error (`connect ECONNREFUSED ...`);
// - aborting calls `ops.fetchAbort(rid)` and rejects with the signal's reason (or errors the
//   body stream with it, once the response has arrived);
// - a request body is sent whole: a stream body is read to its end first.
//
// Response objects built in JS (`new Response(body)`) need no network, so tests can mock fetch.

const { ops } = internal;
const { errnoException } = require('internal/errors');
const { URL } = require('internal/web/url');
const { AbortController, AbortSignal } = require('internal/web/abort');
const { Headers, headerList, setImmutable, fillHeaders } = require('internal/web/headers');
const {
  extractBody,
  streamBody,
  isUnusable,
  cloneBody,
  consumeBytes,
  addBodyMethods,
} = require('internal/web/body');

const kChunk = 65536;
const kInspect = Symbol.for('nodejs.util.inspect.custom');
// Statuses whose responses have no body.
const NULL_BODY_STATUS = [101, 103, 204, 205, 304];
const REDIRECT_STATUS = [301, 302, 303, 307, 308];
const REDIRECT_MODES = ['follow', 'error', 'manual'];
const TOKEN = /^[!#$%&'*+\-.^_`|~0-9A-Za-z]+$/;
// The Fetch Standard's bad ports, which a fetch never connects to.
const BAD_PORTS = new Set([
  0, 1, 7, 9, 11, 13, 15, 17, 19, 20, 21, 22, 23, 25, 37, 42, 43, 53, 69, 77, 79, 87, 95, 101, 102, 103, 104, 109,
  110, 111, 113, 115, 117, 119, 123, 135, 137, 139, 143, 161, 179, 389, 427, 465, 512, 513, 514, 515, 526, 530, 531,
  532, 540, 548, 554, 556, 563, 587, 601, 636, 989, 990, 993, 995, 1719, 1720, 1723, 2049, 3659, 4045, 4190, 5060,
  5061, 6000, 6566, 6665, 6666, 6667, 6668, 6669, 6679, 6697, 10080,
]);
// Methods the Fetch Standard upper-cases.
const NORMALIZED_METHODS = ['DELETE', 'GET', 'HEAD', 'OPTIONS', 'POST', 'PUT'];

function parseURL(input, base = undefined) {
  try {
    return new URL(`${input}`, base);
  } catch (cause) {
    throw new TypeError(`Failed to parse URL from ${input}`, { cause });
  }
}

// An init dictionary: undefined and null are empty.
function dictionary(init, what) {
  if (init === undefined || init === null) return {};
  if (typeof init !== 'object' && typeof init !== 'function') {
    throw new TypeError(`${what}: Expected init to be an object.`);
  }
  return init;
}

// The controller of each following signal, alive while its signal is.
const followerControllers = new WeakMap();
// A following signal that was collected stops listening to its parent.
const followers = new FinalizationRegistry(({ parent, listener }) => {
  parent.removeEventListener('abort', listener);
});

// A signal that aborts when `parent` does, with its reason. The parent holds it only weakly, so a
// long-lived parent (an app-wide signal passed to many fetches) does not keep every one alive.
function followingSignal(parent) {
  const controller = new AbortController();
  const { signal } = controller;
  if (parent) {
    if (parent.aborted) {
      controller.abort(parent.reason);
    } else {
      followerControllers.set(signal, controller);
      const listener = abortFollower(new WeakRef(signal), parent);
      parent.addEventListener('abort', listener, { once: true });
      followers.register(signal, { parent, listener });
    }
  }
  return signal;
}

// Here, not in followingSignal, so that the listener's scope holds the signal only weakly.
function abortFollower(weakSignal, parent) {
  return () => {
    const signal = weakSignal.deref();
    if (signal !== undefined) followerControllers.get(signal).abort(parent.reason);
  };
}

let requestState;

class Request {
  // { method, url, headers, body, redirect, signal, duplex }
  #state;

  static {
    requestState = (request) => request.#state;
  }

  constructor(input, init = undefined) {
    if (arguments.length < 1) {
      throw new TypeError('Request constructor: 1 argument required, but only 0 present.');
    }
    init = dictionary(init, 'Request constructor');
    let state;
    let inputBody = null;
    if (input instanceof Request) {
      const from = input.#state;
      state = { ...from, headers: undefined };
      inputBody = from.body;
      state.headers = new Headers(from.headers);
    } else {
      const url = parseURL(input);
      if (url.username !== '' || url.password !== '') {
        throw new TypeError(`Request cannot be constructed from a URL that includes credentials: ${input}`);
      }
      state = {
        method: 'GET',
        url: url.href,
        headers: new Headers(),
        body: null,
        redirect: 'follow',
        signal: null,
      };
    }

    if (init.method !== undefined) {
      const method = `${init.method}`;
      if (!TOKEN.test(method)) throw new TypeError(`'${method}' is not a valid HTTP method.`);
      const upper = method.toUpperCase();
      if (upper === 'CONNECT' || upper === 'TRACE' || upper === 'TRACK') {
        throw new TypeError(`'${method}' HTTP method is unsupported.`);
      }
      state.method = NORMALIZED_METHODS.includes(upper) ? upper : method;
    }
    if (init.redirect !== undefined) {
      const redirect = `${init.redirect}`;
      if (!REDIRECT_MODES.includes(redirect)) {
        throw new TypeError(
          `Request constructor: ${redirect} is not an accepted type. Expected one of follow, error, manual.`,
        );
      }
      state.redirect = redirect;
    }
    let parentSignal = input instanceof Request ? input.#state.signal : null;
    if (init.signal !== undefined) {
      if (init.signal !== null && !(init.signal instanceof AbortSignal)) {
        throw new TypeError("Failed to construct 'Request': member signal is not of type AbortSignal.");
      }
      parentSignal = init.signal;
    }
    state.signal = followingSignal(parentSignal);
    if (init.headers !== undefined) {
      state.headers = new Headers();
      fillHeaders(state.headers, init.headers);
    }

    const hasBody = init.body !== undefined && init.body !== null;
    if ((hasBody || inputBody !== null) && (state.method === 'GET' || state.method === 'HEAD')) {
      throw new TypeError('Request with GET/HEAD method cannot have body.');
    }
    if (hasBody) {
      const { body, type } = extractBody(init.body);
      if (body.source === null && init.duplex !== 'half') {
        throw new TypeError('RequestInit: duplex option is required when sending a body.');
      }
      if (type !== null && !state.headers.has('content-type')) state.headers.append('content-type', type);
      state.body = body;
    } else if (inputBody !== null) {
      if (isUnusable(inputBody)) {
        throw new TypeError('Cannot construct a Request with a Request object that has already been used.');
      }
      // The body moves to the new request; the input's is used up.
      state.body = streamBody(inputBody.stream);
      state.body.source = inputBody.source;
      const { ReadableStream } = require('internal/web/streams');
      const spent = new ReadableStream();
      spent.getReader().read();
      input.#state.body = streamBody(spent);
    }
    this.#state = state;
  }

  get method() {
    return this.#state.method;
  }

  get url() {
    return this.#state.url;
  }

  get headers() {
    return this.#state.headers;
  }

  get destination() {
    return '';
  }

  get referrer() {
    return 'about:client';
  }

  get referrerPolicy() {
    return '';
  }

  get mode() {
    return 'cors';
  }

  get credentials() {
    return 'same-origin';
  }

  get cache() {
    return 'default';
  }

  get redirect() {
    return this.#state.redirect;
  }

  get integrity() {
    return '';
  }

  get keepalive() {
    return false;
  }

  get isReloadNavigation() {
    return false;
  }

  get isHistoryNavigation() {
    return false;
  }

  get signal() {
    return this.#state.signal;
  }

  get duplex() {
    return 'half';
  }

  get body() {
    return this.#state.body === null ? null : this.#state.body.stream;
  }

  clone() {
    if (isUnusable(this.#state.body)) throw new TypeError('Request.clone: Body has already been consumed.');
    const copy = new Request(this.#state.url);
    copy.#state = {
      ...this.#state,
      headers: new Headers(this.#state.headers),
      body: this.#state.body === null ? null : cloneBody(this.#state.body),
      signal: followingSignal(this.#state.signal),
    };
    return copy;
  }

  get [Symbol.toStringTag]() {
    return 'Request';
  }

  [kInspect](depth, options, inspect) {
    const { method, url, headers, redirect } = this.#state;
    return `Request ${inspect({ method, url, headers, redirect, bodyUsed: this.bodyUsed }, options)}`;
  }
}

addBodyMethods(Request, (r) => requestState(r).body, (r) => requestState(r).headers);

let responseState;
let makeResponse;
// What makeResponse passes the constructor for a response with a given state.
const kMake = Symbol('kMake');

class Response {
  // { type, status, statusText, headers, url, redirected, body }
  #state;

  static {
    responseState = (response) => response.#state;
    makeResponse = (state) => new Response(kMake, state);
  }

  constructor(body = null, init = undefined) {
    if (body === kMake) {
      this.#state = init;
      return;
    }
    init = dictionary(init, 'Response constructor');
    const status = init.status === undefined ? 200 : Number(init.status);
    if (!Number.isInteger(status) || status < 200 || status > 599) {
      throw new RangeError('init["status"] must be in the range of 200 to 599, inclusive.');
    }
    const statusText = init.statusText === undefined ? '' : `${init.statusText}`;
    if (!/^[\t\x20-\x7e\x80-\xff]*$/.test(statusText)) throw new TypeError('Invalid statusText');
    const headers = new Headers();
    if (init.headers !== undefined) fillHeaders(headers, init.headers);
    let extracted = null;
    if (body !== null && body !== undefined) {
      if (NULL_BODY_STATUS.includes(status)) {
        throw new TypeError(`Response constructor: Invalid response status code ${status}`);
      }
      const { body: b, type } = extractBody(body);
      if (type !== null && !headers.has('content-type')) headers.append('content-type', type);
      extracted = b;
    }
    this.#state = { type: 'default', status, statusText, headers, url: '', redirected: false, body: extracted };
  }

  static error() {
    const headers = new Headers();
    setImmutable(headers);
    return makeResponse({ type: 'error', status: 0, statusText: '', headers, url: '', redirected: false, body: null });
  }

  static json(data, init = undefined) {
    const text = JSON.stringify(data);
    if (text === undefined) throw new TypeError('Value is not JSON serializable');
    init = dictionary(init, 'Response.json');
    const response = new Response(text, { ...init, headers: undefined });
    const headers = response.#state.headers;
    for (const [name] of [...headerList(headers)]) headers.delete(name);
    if (init.headers !== undefined) fillHeaders(headers, init.headers);
    if (!headers.has('content-type')) headers.append('content-type', 'application/json');
    return response;
  }

  static redirect(url, status = 302) {
    const parsed = parseURL(url);
    status = Number(status);
    if (!REDIRECT_STATUS.includes(status)) throw new RangeError(`Invalid status code ${status}`);
    const headers = new Headers({ location: parsed.href });
    setImmutable(headers);
    return makeResponse({ type: 'default', status, statusText: '', headers, url: '', redirected: false, body: null });
  }

  get type() {
    return this.#state.type;
  }

  get url() {
    return this.#state.url;
  }

  get redirected() {
    return this.#state.redirected;
  }

  get status() {
    return this.#state.status;
  }

  get ok() {
    return this.#state.status >= 200 && this.#state.status <= 299;
  }

  get statusText() {
    return this.#state.statusText;
  }

  get headers() {
    return this.#state.headers;
  }

  get body() {
    return this.#state.body === null ? null : this.#state.body.stream;
  }

  clone() {
    if (isUnusable(this.#state.body)) throw new TypeError('Response.clone: Body has already been consumed.');
    const headers = new Headers(this.#state.headers);
    if (this.#state.type !== 'default') setImmutable(headers);
    return makeResponse({
      ...this.#state,
      headers,
      body: this.#state.body === null ? null : cloneBody(this.#state.body),
    });
  }

  get [Symbol.toStringTag]() {
    return 'Response';
  }

  [kInspect](depth, options, inspect) {
    const s = this.#state;
    const shown = {
      status: s.status,
      statusText: s.statusText,
      headers: s.headers,
      body: this.body,
      bodyUsed: this.bodyUsed,
      ok: this.ok,
      redirected: s.redirected,
      type: s.type,
      url: s.url,
    };
    return `Response ${inspect(shown, options)}`;
  }
}

addBodyMethods(Response, (r) => responseState(r).body, (r) => responseState(r).headers);

// The cause of a failed fetch from the op's error: a system error as Node's
// (`connect ECONNREFUSED 127.0.0.1:1`), or a plain Error.
function failureCause(raw, url) {
  if (raw.syscall === undefined) return new Error(raw.message);
  const { hostname, port, protocol } = new URL(url);
  const host = hostname.startsWith('[') ? hostname.slice(1, -1) : hostname;
  if (raw.syscall === 'getaddrinfo') {
    const err = errnoException(raw, 'getaddrinfo', host);
    err.hostname = host;
    return err;
  }
  const portNumber = port === '' ? (protocol === 'https:' ? 443 : 80) : Number(port);
  const err = errnoException(raw, raw.syscall, `${host}:${portNumber}`);
  err.address = host;
  err.port = portNumber;
  return err;
}

function withoutFragment(href) {
  const url = new URL(href);
  url.hash = '';
  return url.href;
}

// The request's headers plus the ones Node's fetch adds when they are missing.
function requestHeaders(headers) {
  const list = headerList(headers).map(([name, value]) => [name, value]);
  const defaults = [
    ['accept', '*/*'],
    ['accept-language', '*'],
    ['sec-fetch-mode', 'cors'],
    ['user-agent', 'node'],
  ];
  for (const [name, value] of defaults) if (!headers.has(name)) list.push([name, value]);
  return list;
}

// What frees a fetched body that is never read to its end: once its stream is collected, the
// resource (and so the connection) is closed and the fetch stops listening to its signal.
const bodies = new FinalizationRegistry(({ rid, signal, listener }) => {
  ops.fetchAbort(rid);
  signal.removeEventListener('abort', listener);
  bodyFreed();
});

// An unread body holds a socket but very little JS memory, so SpiderMonkey's own heuristics may
// not collect for a long time (V8 scavenges far more often). So once kGcEvery more bodies are
// alive than after the last check, fetch asks for a full GC; the registry then frees the
// collected ones.
const kGcEvery = 64;
// Fetched bodies neither finished nor collected.
let liveBodies = 0;
let liveAfterGc = 0;

function bodyMade() {
  liveBodies++;
  if (liveBodies - liveAfterGc >= kGcEvery) {
    ops.gc();
    liveAfterGc = liveBodies;
  }
}

function bodyFreed() {
  liveBodies--;
  if (liveBodies < liveAfterGc) liveAfterGc = liveBodies;
}

// How each live fetched body's stream is errored on abort: stream -> abort(reason).
const bodyAborts = new WeakMap();

// The body of a fetched response: a byte stream over the io resource `rid`. `onDone` runs once
// it ends, fails or is cancelled.
function networkBody(rid, onDone) {
  const { ReadableStream } = require('internal/web/streams');
  let controller;
  let finished = false;
  const finish = () => {
    if (finished) return false;
    finished = true;
    onDone();
    return true;
  };
  const stream = new ReadableStream(
    {
      type: 'bytes',
      start(c) {
        controller = c;
      },
      pull(c) {
        return ops.ioRead(rid, kChunk).then(
          (bytes) => {
            if (finished) return;
            if (bytes === null) {
              finish();
              ops.fetchAbort(rid);
              c.close();
              c.byobRequest?.respond(0);
            } else {
              c.enqueue(bytes);
            }
          },
          (raw) => {
            if (!finish()) return;
            ops.fetchAbort(rid);
            c.error(new TypeError('terminated', { cause: new Error(raw.message) }));
          },
        );
      },
      cancel() {
        if (finish()) ops.fetchAbort(rid);
      },
    },
    { highWaterMark: 0 },
  );
  bodyAborts.set(stream, (reason) => {
    if (!finish()) return;
    ops.fetchAbort(rid);
    controller.error(reason);
  });
  return stream;
}

// The abort handler once the head has arrived: it errors the body, which it holds only weakly
// (the signal may outlive it).
function abortBody(weakStream, rid) {
  return (reason) => {
    const stream = weakStream.deref();
    if (stream === undefined) ops.fetchAbort(rid);
    else bodyAborts.get(stream)(reason);
  };
}

// The signal's listener; `watch.onAbort` is what an abort does at the moment.
function abortListener(watch, signal) {
  return () => watch.onAbort(signal.reason);
}

function fetch(input, init = undefined) {
  return new Promise((resolve, reject) => {
    const request = new Request(input, init);
    const state = requestState(request);
    const { signal } = state;
    if (signal.aborted) {
      // As Node, a body already given is cancelled.
      state.body?.stream.cancel(signal.reason).catch(() => {});
      throw signal.reason;
    }
    const url = new URL(state.url);
    if ((url.protocol === 'http:' || url.protocol === 'https:') && url.port !== '' && BAD_PORTS.has(Number(url.port))) {
      throw new TypeError('fetch failed', { cause: new Error('bad port') });
    }
    const rid = ops.fetchOpen();
    // Until the response arrives, an abort rejects the fetch; then it errors the body. Nothing
    // in this scope may refer to the response's body stream, or the signal would keep it alive.
    const watch = {
      onAbort(reason) {
        ops.fetchAbort(rid);
        reject(reason);
      },
    };
    const listener = abortListener(watch, signal);
    signal.addEventListener('abort', listener, { once: true });
    const done = () => {
      signal.removeEventListener('abort', listener);
      if (bodies.unregister(watch)) bodyFreed();
    };

    const bodyBytes = state.body === null ? Promise.resolve(undefined) : consumeBytes(state.body);
    bodyBytes
      .then((body) => {
        if (signal.aborted) return undefined;
        return ops.fetchStart({
          rid,
          method: state.method,
          url: state.url,
          headers: requestHeaders(state.headers),
          body,
          redirect: state.redirect,
        });
      })
      .then(
        (head) => {
          if (head === undefined || signal.aborted) return;
          resolve(networkResponse(head, rid, state.method, watch, done, signal, listener));
        },
        (raw) => {
          done();
          if (signal.aborted) return;
          ops.fetchAbort(rid);
          if (raw instanceof Error) {
            reject(raw);
            return;
          }
          reject(new TypeError('fetch failed', { cause: failureCause(raw, state.url) }));
        },
      );
  });
}

// The Response of a fetch whose head arrived. Its own function, so that fetch's scope never
// holds the body stream.
function networkResponse(head, rid, method, watch, done, signal, listener) {
  const headers = new Headers();
  for (const [name, value] of head.headers) headers.append(name, value);
  setImmutable(headers);
  let body = null;
  if (method === 'HEAD' || NULL_BODY_STATUS.includes(head.status)) {
    ops.fetchAbort(rid);
    done();
  } else {
    const stream = networkBody(rid, done);
    body = streamBody(stream);
    watch.onAbort = abortBody(new WeakRef(stream), rid);
    bodies.register(stream, { rid, signal, listener }, watch);
    bodyMade();
  }
  return makeResponse({
    type: 'basic',
    status: head.status,
    statusText: head.statusText,
    headers,
    url: withoutFragment(head.url),
    redirected: head.redirected,
    body,
  });
}

module.exports = { fetch, Request, Response, BAD_PORTS };
