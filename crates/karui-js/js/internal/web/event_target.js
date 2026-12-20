'use strict';

// Event, CustomEvent and EventTarget (the DOM Standard's, without a tree: an event reaches only
// its target).
// A listener that throws does not stop the others; its error is reported as an uncaught
// exception on the next tick, as in Node.

const { coded, invalidArgInstance } = require('internal/errors');
const { DOMException } = require('internal/web/dom_exception');
const { now } = require('internal/web/performance');

function missingArgs(name) {
  return coded(TypeError, 'ERR_MISSING_ARGS', `The "${name}" argument must be specified`);
}

// Dispatch state that EventTarget sets on an Event (assigned in Event's static block).
let beginDispatch;
let endDispatch;
let setPassive;
let markTrusted;
let stoppedImmediately;

const NONE = 0;
const AT_TARGET = 2;

class Event {
  #type;
  #bubbles;
  #cancelable;
  #composed;
  #timeStamp = now();
  #defaultPrevented = false;
  #target = null;
  #currentTarget = null;
  #dispatching = false;
  #passive = false;
  #stopImmediate = false;
  #propagationStopped = false;
  #trusted = false;

  static {
    beginDispatch = (event, target) => {
      event.#target = target;
      event.#currentTarget = target;
      event.#dispatching = true;
    };
    endDispatch = (event) => {
      event.#currentTarget = null;
      event.#dispatching = false;
      event.#passive = false;
    };
    setPassive = (event, passive) => {
      event.#passive = passive;
    };
    markTrusted = (event) => {
      event.#trusted = true;
      return event;
    };
    stoppedImmediately = (event) => event.#stopImmediate;
  }

  constructor(type, options = undefined) {
    if (arguments.length === 0) throw missingArgs('type');
    this.#type = `${type}`;
    this.#bubbles = Boolean(options && options.bubbles);
    this.#cancelable = Boolean(options && options.cancelable);
    this.#composed = Boolean(options && options.composed);
  }

  get type() {
    return this.#type;
  }

  get bubbles() {
    return this.#bubbles;
  }

  get cancelable() {
    return this.#cancelable;
  }

  get composed() {
    return this.#composed;
  }

  get timeStamp() {
    return this.#timeStamp;
  }

  get defaultPrevented() {
    return this.#cancelable && this.#defaultPrevented;
  }

  get returnValue() {
    return !this.defaultPrevented;
  }

  get target() {
    return this.#target;
  }

  get currentTarget() {
    return this.#currentTarget;
  }

  get srcElement() {
    return this.#target;
  }

  get eventPhase() {
    return this.#dispatching ? AT_TARGET : NONE;
  }

  get isTrusted() {
    return this.#trusted;
  }

  get cancelBubble() {
    return this.#propagationStopped;
  }

  set cancelBubble(value) {
    if (value) this.#propagationStopped = true;
  }

  composedPath() {
    return this.#dispatching ? [this.#currentTarget] : [];
  }

  preventDefault() {
    if (!this.#passive) this.#defaultPrevented = true;
  }

  stopPropagation() {
    this.#propagationStopped = true;
  }

  stopImmediatePropagation() {
    this.#propagationStopped = true;
    this.#stopImmediate = true;
  }

  get [Symbol.toStringTag]() {
    return 'Event';
  }
}

for (const [name, value] of [['NONE', 0], ['CAPTURING_PHASE', 1], ['AT_TARGET', 2], ['BUBBLING_PHASE', 3]]) {
  Object.defineProperty(Event, name, { value, enumerable: true });
  Object.defineProperty(Event.prototype, name, { value, enumerable: true });
}

// An internal listener option (Node's): the listener still runs after an earlier one called
// stopImmediatePropagation(), as events.once's abort listener must.
const kResistStopPropagation = Symbol('kResistStopPropagation');

function listenerOptions(options) {
  if (typeof options === 'boolean') return { capture: options, once: false, passive: false, signal: undefined, resist: false };
  if (options === null || options === undefined) return { capture: false, once: false, passive: false, signal: undefined, resist: false };
  return {
    capture: Boolean(options.capture),
    once: Boolean(options.once),
    passive: Boolean(options.passive),
    signal: options.signal,
    resist: Boolean(options[kResistStopPropagation]),
  };
}

function validateListener(listener) {
  if (listener !== null && typeof listener !== 'function' && typeof listener !== 'object') {
    throw invalidArgInstance('listener', 'EventListener', listener);
  }
}

// Reports an error a listener threw, without stopping the dispatch.
function reportListenerError(err) {
  require('internal/process').process.nextTick(() => {
    throw err;
  });
}

// The listeners of `type` on an EventTarget (node:events getEventListeners), and its brand check.
let listenersOf;
let isEventTarget;

class EventTarget {
  // type -> [{ listener, capture, once, passive, removed }], in the order they were added.
  #listeners = new Map();

  static {
    listenersOf = (target, type) => (target.#listeners.get(`${type}`) || []).map((entry) => entry.listener);
    isEventTarget = (value) => value !== null && typeof value === 'object' && #listeners in value;
  }

  addEventListener(type, listener, options = undefined) {
    if (arguments.length < 2) throw missingArgs(arguments.length === 0 ? 'type' : 'listener');
    validateListener(listener);
    if (listener === null) return;
    const { capture, once, passive, signal, resist } = listenerOptions(options);
    if (signal !== undefined && signal !== null && signal.aborted) return;
    type = `${type}`;
    let list = this.#listeners.get(type);
    if (list === undefined) {
      list = [];
      this.#listeners.set(type, list);
    }
    if (list.some((entry) => entry.listener === listener && entry.capture === capture)) return;
    list.push({ listener, capture, once, passive, resist, removed: false });
    if (signal !== undefined && signal !== null) {
      signal.addEventListener('abort', () => this.removeEventListener(type, listener, { capture }), { once: true });
    }
  }

  removeEventListener(type, listener, options = undefined) {
    if (arguments.length < 2) throw missingArgs(arguments.length === 0 ? 'type' : 'listener');
    const { capture } = listenerOptions(options);
    const list = this.#listeners.get(`${type}`);
    if (list === undefined) return;
    const i = list.findIndex((entry) => entry.listener === listener && entry.capture === capture);
    if (i < 0) return;
    list[i].removed = true;
    list.splice(i, 1);
  }

  dispatchEvent(event) {
    if (!(event instanceof Event)) throw invalidArgInstance('event', 'Event', event);
    if (event.eventPhase !== NONE) throw new DOMException('The event is already being dispatched', 'InvalidStateError');
    const list = this.#listeners.get(event.type);
    beginDispatch(event, this);
    try {
      for (const entry of list === undefined ? [] : [...list]) {
        if (entry.removed || (stoppedImmediately(event) && !entry.resist)) continue;
        if (entry.once) this.removeEventListener(event.type, entry.listener, { capture: entry.capture });
        setPassive(event, entry.passive);
        try {
          const { listener } = entry;
          if (typeof listener === 'function') Reflect.apply(listener, this, [event]);
          else if (typeof listener.handleEvent === 'function') Reflect.apply(listener.handleEvent, listener, [event]);
        } catch (err) {
          reportListenerError(err);
        }
      }
    } finally {
      endDispatch(event);
    }
    return !event.defaultPrevented;
  }

  get [Symbol.toStringTag]() {
    return 'EventTarget';
  }
}

class CustomEvent extends Event {
  #detail;

  constructor(type, options = undefined) {
    if (arguments.length === 0) throw missingArgs('type');
    super(type, options);
    this.#detail = options?.detail ?? null;
  }

  get detail() {
    return this.#detail;
  }

  get [Symbol.toStringTag]() {
    return 'CustomEvent';
  }
}

// An event the platform fires (isTrusted), such as AbortSignal's 'abort'.
function trustedEvent(type) {
  return markTrusted(new Event(type));
}

module.exports = {
  Event,
  EventTarget,
  CustomEvent,
  trustedEvent,
  listenersOf,
  isEventTarget,
  kResistStopPropagation,
};
