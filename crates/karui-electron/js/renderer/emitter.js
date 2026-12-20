'use strict';
// A small EventEmitter for the page: `ipcRenderer`, the preload's `process` and `require('events')`.
// A listener that throws does not stop the others; its error is rethrown on a timer so it shows up
// as an uncaught exception of the page.

const { Map, Array, setTimeout } = globalThis;

class Emitter {
  constructor() {
    Object.defineProperty(this, '_events', { value: new Map(), enumerable: false });
  }

  _add(name, fn, once, prepend) {
    if (typeof fn !== 'function') throw new TypeError('The "listener" argument must be of type function');
    let list = this._events.get(name);
    if (!list) this._events.set(name, (list = []));
    const entry = { fn, once };
    if (prepend) list.unshift(entry);
    else list.push(entry);
    return this;
  }

  on(name, fn) {
    return this._add(name, fn, false, false);
  }

  addListener(name, fn) {
    return this._add(name, fn, false, false);
  }

  prependListener(name, fn) {
    return this._add(name, fn, false, true);
  }

  once(name, fn) {
    return this._add(name, fn, true, false);
  }

  off(name, fn) {
    return this.removeListener(name, fn);
  }

  removeListener(name, fn) {
    const list = this._events.get(name);
    if (!list) return this;
    for (let i = list.length - 1; i >= 0; i--) {
      if (list[i].fn === fn) {
        list.splice(i, 1);
        break;
      }
    }
    if (list.length === 0) this._events.delete(name);
    return this;
  }

  removeAllListeners(name) {
    if (name === undefined) this._events.clear();
    else this._events.delete(name);
    return this;
  }

  listenerCount(name) {
    const list = this._events.get(name);
    return list ? list.length : 0;
  }

  listeners(name) {
    const list = this._events.get(name);
    return list ? list.map((e) => e.fn) : [];
  }

  eventNames() {
    return Array.from(this._events.keys());
  }

  setMaxListeners() {
    return this;
  }

  emit(name, ...args) {
    const list = this._events.get(name);
    if (!list || list.length === 0) return false;
    for (const entry of list.slice()) {
      if (entry.once) this.removeListener(name, entry.fn);
      try {
        entry.fn.apply(this, args);
      } catch (err) {
        setTimeout(() => {
          throw err;
        }, 0);
      }
    }
    return true;
  }
}

module.exports = { Emitter };
