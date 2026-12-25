'use strict';
// The renderer runtime: runs first in every top-level page (as a user script), before any page
// script. It takes what it needs from the page's globals, builds `ipcRenderer`, `contextBridge`
// and `webUtils`, runs the window's preload and leaves one hook for the host:
// `window.__rustronDeliver(nonce, text)`.
//
// Messages out are the page's own `console.log` (captured here) carrying a secret nonce:
// `\u0001rustron:<nonce>:<codec text>`. The host recognises the prefix and keeps those lines out of
// the console-message stream.

const { createWire } = require('shared/wire');
const { createIpcRenderer } = require('renderer/ipc_renderer');
const { createContextBridge } = require('renderer/context_bridge');
const { createPreloadRequire } = require('renderer/preload_require');
const { Emitter } = require('renderer/emitter');
const appRegion = require('renderer/app_region');

const { Object, Error } = globalThis;

// `cloneNative` is the engine's structured clone (`{ serialize, deserialize }`) or null.
function start(cfg, preload, cloneNative) {
  const window = globalThis;
  const consoleLog = window.console.log;
  const consoleError = window.console.error;
  const consoleObject = window.console;
  const post = (text) => consoleLog.call(consoleObject, `\u0001rustron:${cfg.nonce}:${text}`);

  const { ipcRenderer, deliver } = createIpcRenderer(post, createWire(cloneNative));
  const contextBridge = createContextBridge(window);
  // The files of a drop are `{ name, path, size, type }` objects (the preload and the page share one
  // realm in this runtime), so the path is the object's own.
  const webUtils = { getPathForFile: (file) => (file !== null && typeof file === 'object' && typeof file.path === 'string' ? file.path : '') };

  // The hook the host calls. Non-enumerable and fixed; a call with the wrong nonce does nothing.
  Object.defineProperty(window, '__rustronDeliver', {
    value: function __rustronDeliver(nonce, text) {
      if (nonce !== cfg.nonce) return;
      deliver(String(text));
    },
    writable: false,
    enumerable: false,
    configurable: false,
  });

  // Tells the host the runtime exists: sends to the page wait for this. Plain text, not codec.
  post('hello');
  if (cfg.frameless) appRegion.install(window, post);

  if (!preload) return;
  const process = new Emitter();
  Object.assign(process, {
    platform: cfg.platform,
    arch: cfg.arch,
    type: 'renderer',
    sandboxed: true,
    contextIsolated: true,
    versions: cfg.versions,
    env: {},
    argv: [],
    execPath: '',
    pid: 0,
  });
  const electron = { ipcRenderer, contextBridge, webUtils };
  const module = { exports: {} };
  try {
    preload.call(module.exports, module.exports, createPreloadRequire(electron, window), module, process, cfg.preloadPath, '');
  } catch (err) {
    consoleError.call(consoleObject, `Unable to load preload script: ${cfg.preloadPath}`);
    consoleError.call(consoleObject, err && err.stack ? err.stack : String(err));
  }
}

module.exports = { start };
