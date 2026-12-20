'use strict';
// What a preload can `require` (Electron's sandboxed preload, narrowed): `electron` (the renderer
// half), `events`, `timers` and `url`. Anything else is an error.

const { Emitter } = require('renderer/emitter');

const { Error } = globalThis;

function createPreloadRequire(electron, window) {
  const modules = {
    electron,
    events: Object.assign(Emitter, { EventEmitter: Emitter }),
    timers: {
      setTimeout: window.setTimeout.bind(window),
      clearTimeout: window.clearTimeout.bind(window),
      setInterval: window.setInterval.bind(window),
      clearInterval: window.clearInterval.bind(window),
      setImmediate: window.setImmediate ? window.setImmediate.bind(window) : (fn, ...a) => window.setTimeout(fn, 0, ...a),
      clearImmediate: window.clearImmediate ? window.clearImmediate.bind(window) : (id) => window.clearTimeout(id),
    },
    url: { URL: window.URL, URLSearchParams: window.URLSearchParams },
  };
  return function preloadRequire(name) {
    const bare = String(name).startsWith('node:') ? String(name).slice(5) : String(name);
    if (Object.prototype.hasOwnProperty.call(modules, bare)) return modules[bare];
    throw new Error(`module not found: ${name} (Rustron preload sandbox)`);
  };
}

module.exports = { createPreloadRequire };
