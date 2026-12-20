'use strict';

// AbortController and AbortSignal (the DOM Standard's), with AbortSignal.abort, .timeout and
// .any. A timeout's timer is unref'd: it does not keep the process alive, as in Node.

const { coded, invalidArgType, outOfRange } = require('internal/errors');
const { DOMException } = require('internal/web/dom_exception');
const { EventTarget, trustedEvent } = require('internal/web/event_target');
const { globals: timers } = require('internal/timers');

const kCreate = Symbol('kCreate');

// Assigned in AbortSignal's static block.
let signalAbort;

function abortError() {
  return new DOMException('This operation was aborted', 'AbortError');
}

class AbortSignal extends EventTarget {
  #aborted = false;
  #reason = undefined;
  #onabort = null;

  static {
    // Aborts `signal` with `reason` once, firing 'abort'.
    signalAbort = (signal, reason) => {
      if (signal.#aborted) return;
      signal.#aborted = true;
      signal.#reason = reason;
      signal.dispatchEvent(trustedEvent('abort'));
    };
  }

  constructor(key = undefined) {
    if (key !== kCreate) throw coded(TypeError, 'ERR_ILLEGAL_CONSTRUCTOR', 'Illegal constructor');
    super();
  }

  get aborted() {
    return this.#aborted;
  }

  get reason() {
    return this.#reason;
  }

  throwIfAborted() {
    if (this.#aborted) throw this.#reason;
  }

  get onabort() {
    return this.#onabort;
  }

  set onabort(handler) {
    if (this.#onabort !== null) this.removeEventListener('abort', this.#onabort);
    this.#onabort = typeof handler === 'function' ? handler : null;
    if (this.#onabort !== null) this.addEventListener('abort', this.#onabort);
  }

  static abort(reason = abortError()) {
    const signal = new AbortSignal(kCreate);
    signalAbort(signal, reason);
    return signal;
  }

  static timeout(delay) {
    if (typeof delay !== 'number') throw invalidArgType('delay', 'number', delay);
    if (!Number.isInteger(delay) || delay < 0 || delay > 2 ** 32 - 1) {
      throw outOfRange('delay', `an integer >= 0 && <= ${2 ** 32 - 1}`, delay);
    }
    const signal = new AbortSignal(kCreate);
    const timer = timers.setTimeout(() => {
      signalAbort(signal, new DOMException('The operation was aborted due to timeout', 'TimeoutError'));
    }, delay);
    timer.unref();
    return signal;
  }

  static any(signals) {
    if (signals === null || typeof signals !== 'object' || typeof signals[Symbol.iterator] !== 'function') {
      throw invalidArgType('signals', 'an Iterable', signals);
    }
    const sources = [...signals];
    for (const source of sources) {
      if (!(source instanceof AbortSignal)) throw invalidArgType('signals[0]', 'an instance of AbortSignal', source);
    }
    const signal = new AbortSignal(kCreate);
    const aborted = sources.find((source) => source.aborted);
    if (aborted !== undefined) {
      signalAbort(signal, aborted.reason);
      return signal;
    }
    for (const source of sources) {
      source.addEventListener('abort', () => signalAbort(signal, source.reason), { once: true });
    }
    return signal;
  }

  get [Symbol.toStringTag]() {
    return 'AbortSignal';
  }
}

class AbortController {
  #signal = new AbortSignal(kCreate);

  get signal() {
    return this.#signal;
  }

  abort(reason = abortError()) {
    signalAbort(this.#signal, reason);
  }

  get [Symbol.toStringTag]() {
    return 'AbortController';
  }
}

module.exports = { AbortController, AbortSignal };
