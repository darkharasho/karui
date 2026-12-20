'use strict';

// Node's timers on Rust ops (src/ops/timers.rs). Rust keeps the deadlines and the immediate
// queue; the event loop calls `runTimer(id)` for each due timer and `runImmediate(id)` for each
// immediate, then runs a microtask checkpoint. Each Timeout and Immediate is a liveness handle
// whose id is the handle id: `unref()` lets the process exit while it is pending.

const { ops } = internal;
const { invalidArgType } = require('internal/errors');

const TIMEOUT_MAX = 2 ** 31 - 1;

// Armed or running timeouts, and queued immediates, by id.
const timeouts = new Map();
const immediates = new Map();

// internal/process.js, loaded on first use: it loads after this module.
let processInternals;
function processInternal() {
  if (processInternals === undefined) processInternals = require('internal/process');
  return processInternals;
}

// Called after each macrotask callback: process.nextTick callbacks and promise jobs, in Node's
// order.
function runNextTicks() {
  processInternal().processTicksAndRejections();
}

function validateCallback(callback) {
  if (typeof callback !== 'function') throw invalidArgType('callback', 'function', callback);
}

let warnedNegativeNumber = false;
let warnedNotNumber = false;

// Node's coercion: anything outside 1..2^31-1 (or NaN) becomes 1 ms, with a warning (negative
// and NaN ones once per process). Node schedules on whole milliseconds, so the delay is
// truncated: timers of 1 and 1.8 ms run in the order they were set.
function delayOf(after) {
  if (after === undefined) return 1;
  after *= 1;
  if (!(after >= 1 && after <= TIMEOUT_MAX)) {
    if (after > TIMEOUT_MAX) {
      process.emitWarning(`${after} does not fit into a 32-bit signed integer.` +
                          '\nTimeout duration was set to 1.', 'TimeoutOverflowWarning');
    } else if (after < 0 && !warnedNegativeNumber) {
      warnedNegativeNumber = true;
      process.emitWarning(`${after} is a negative number.` +
                          '\nTimeout duration was set to 1.', 'TimeoutNegativeWarning');
    } else if (Number.isNaN(after) && !warnedNotNumber) {
      warnedNotNumber = true;
      process.emitWarning(`${after} is not a number.` +
                          '\nTimeout duration was set to 1.', 'TimeoutNaNWarning');
    }
    return 1;
  }
  return Math.trunc(after);
}

const { apply } = Reflect;

class Timeout {
  #id;
  #after;
  #callback;
  #args;
  #repeat;
  #refed = true;
  // 'armed' | 'running' | 'fired' | 'cleared'
  #state = 'armed';
  // Set once the id has been seen as a primitive, which lets clearTimeout(id) find it (as in Node).
  #known = false;

  constructor(callback, after, args, repeat) {
    this.#after = after;
    this.#callback = callback;
    this.#args = args;
    this.#repeat = repeat;
    this.#id = ops.timerStart(after);
    timeouts.set(this.#id, this);
  }

  static run(timer) {
    timer.#run();
  }

  static clear(timer) {
    timer.#clear();
  }

  static isKnown(timer) {
    return timer.#known;
  }

  #run() {
    this.#state = 'running';
    try {
      apply(this.#callback, this, this.#args);
    } finally {
      if (this.#state === 'running') {
        if (this.#repeat) {
          this.#state = 'armed';
          ops.timerRestart(this.#id, this.#after, this.#refed);
        } else {
          this.#state = 'fired';
          timeouts.delete(this.#id);
          ops.timerClear(this.#id);
        }
      }
    }
    runNextTicks();
  }

  #clear() {
    if (this.#state === 'cleared') return;
    const live = this.#state === 'armed' || this.#state === 'running';
    this.#state = 'cleared';
    timeouts.delete(this.#id);
    if (live) ops.timerClear(this.#id);
  }

  #live() {
    return this.#state === 'armed' || this.#state === 'running';
  }

  // ref, unref and hasRef do nothing on a `this` that isn't a Timeout, as in Node.
  ref() {
    if (!(#id in this)) return this;
    this.#refed = true;
    if (this.#live()) ops.handleRef(this.#id);
    return this;
  }

  unref() {
    if (!(#id in this)) return this;
    this.#refed = false;
    if (this.#live()) ops.handleUnref(this.#id);
    return this;
  }

  hasRef() {
    return #id in this ? this.#refed : undefined;
  }

  // Restarts the countdown from now, and brings back a timer that has already fired.
  refresh() {
    if (this.#state !== 'cleared') {
      this.#state = 'armed';
      timeouts.set(this.#id, this);
      ops.timerRestart(this.#id, this.#after, this.#refed);
    }
    return this;
  }

  close() {
    this.#clear();
    return this;
  }

  [Symbol.toPrimitive]() {
    this.#known = true;
    return this.#id;
  }
}

class Immediate {
  #id;
  #callback;
  #args;
  #refed = true;

  constructor(callback, args) {
    this.#callback = callback;
    this.#args = args;
    this.#id = ops.immediateStart();
    immediates.set(this.#id, this);
  }

  static run(immediate) {
    immediate.#run();
  }

  static clear(immediate) {
    if (immediates.delete(immediate.#id)) ops.immediateClear(immediate.#id);
  }

  // Rust has already released the handle.
  #run() {
    immediates.delete(this.#id);
    apply(this.#callback, this, this.#args);
    runNextTicks();
  }

  ref() {
    this.#refed = true;
    if (immediates.has(this.#id)) ops.handleRef(this.#id);
    return this;
  }

  unref() {
    this.#refed = false;
    if (immediates.has(this.#id)) ops.handleUnref(this.#id);
    return this;
  }

  hasRef() {
    return this.#refed;
  }
}

function setTimeout(callback, after, ...args) {
  validateCallback(callback);
  return new Timeout(callback, delayOf(after), args, false);
}

function setInterval(callback, repeat, ...args) {
  validateCallback(callback);
  return new Timeout(callback, delayOf(repeat), args, true);
}

function clearTimeout(timer) {
  if (timer instanceof Timeout) {
    Timeout.clear(timer);
  } else if (typeof timer === 'number' || typeof timer === 'string') {
    const found = timeouts.get(Number(timer));
    if (found !== undefined && Timeout.isKnown(found)) Timeout.clear(found);
  }
}

function clearInterval(timer) {
  clearTimeout(timer);
}

function setImmediate(callback, ...args) {
  validateCallback(callback);
  return new Immediate(callback, args);
}

function clearImmediate(immediate) {
  if (immediate instanceof Immediate) Immediate.clear(immediate);
}

const resolved = Promise.resolve();
const then = Promise.prototype.then;

// A callback that throws is an uncaught exception, as in Node.
function queueMicrotask(callback) {
  validateCallback(callback);
  then.call(resolved, () => {
    try {
      callback();
    } catch (err) {
      processInternal().triggerUncaughtException(err, false);
    }
  });
}

// Event loop hooks.
function runTimer(id) {
  const timer = timeouts.get(id);
  if (timer !== undefined) Timeout.run(timer);
}

function runImmediate(id) {
  const immediate = immediates.get(id);
  if (immediate !== undefined) Immediate.run(immediate);
}

module.exports = {
  globals: {
    setTimeout,
    setInterval,
    setImmediate,
    clearTimeout,
    clearInterval,
    clearImmediate,
    queueMicrotask,
  },
  Timeout,
  Immediate,
  runTimer,
  runImmediate,
  runNextTicks,
};
