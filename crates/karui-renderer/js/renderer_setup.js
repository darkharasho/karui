'use strict';
// Runs in a renderer's runtime before anything else: turns the runtime into a page. `window` is
// the global object, `console` posts to the host, Node's `process` and `Buffer` are removed from
// the global scope, then the renderer user script and the page's scripts run, and a loop hands the
// messages the host sends to the page (`__karuiDeliver` for IPC, `__karuiDispatch` for events).

const { ops } = internal;
const util = require('internal/loader').requireBuiltin('util');
const dom = require('dom');

const boot = ops.rendererBoot();
const nodeProcess = process;

const levels = { log: 'info', info: 'info', debug: 'debug', warn: 'warning', error: 'error', trace: 'debug' };
const pageConsole = {};
for (const [name, level] of Object.entries(levels)) {
  pageConsole[name] = (...args) => ops.rendererConsole(level, util.format(...args));
}
const define = (key, value) =>
  Object.defineProperty(globalThis, key, { value, writable: true, enumerable: true, configurable: true });
define('console', pageConsole);
define('window', globalThis);
define('self', globalThis);
define('top', globalThis);
const page = dom.install({
  viewport: boot.viewport,
  platform: boot.platform,
  title: boot.title === null ? '' : boot.title,
  commit: (text) => ops.karuiCommit(text),
  layout: (id) => ops.karuiLayout(id),
  openExternal: (url) => ops.karuiOpenExternal(url),
  clipboard: (kind, text) => ops.karuiClipboard(kind, text),
  storage: { load: () => ops.karuiStorageLoad(), save: (patch) => ops.karuiStorageSave(patch) },
  warn: (message) => ops.rendererConsole('warning', message),
  setTitle: (title) => ops.rendererTitle(title),
  report: (err) => ops.rendererConsole('error', `Uncaught ${err && err.stack ? err.stack : String(err)}`),
});
// The page stays on its own document: there is no navigation in the spike.
define('location', {
  protocol: 'data:',
  get href() {
    return 'data:text/html';
  },
});
// A page never gets a window back.
define('open', () => null);

// A page has no Node.
delete globalThis.process;
delete globalThis.Buffer;
delete globalThis.global;

// fetch() of a scheme only the host knows (a protocol the app handles) goes through the host.
const pendingProtocol = new Map();
const realFetch = globalThis.fetch;
define('fetch', async function fetch(input, init) {
  const url = String(input && input.url !== undefined ? input.url : input);
  const scheme = url.slice(0, Math.max(url.indexOf(':'), 0)).toLowerCase();
  if (['', 'http', 'https', 'data', 'blob', 'file'].includes(scheme)) return realFetch(input, init);
  const method = String((init && init.method) || (input && input.method) || 'GET').toUpperCase();
  const id = ops.rendererProtocol(url, method);
  return new Promise((resolve) => pendingProtocol.set(id, resolve));
});

const uncaught = (err) => ops.rendererConsole('error', `Uncaught ${err && err.stack ? err.stack : String(err)}`);
// A throw out of a timer or animation frame callback is reported like any other uncaught error and
// the runtime carries on.
nodeProcess.on('uncaughtException', uncaught);

function run(source, name) {
  try {
    ops.compileFunction(source, name, []).call(globalThis);
  } catch (err) {
    uncaught(err);
  }
}

// The engine's structured clone for the renderer user script only: it takes the capability and
// deletes it, and it is deleted again below so a page script never sees it. Configurable, because
// the user script is strict mode and `delete` of a non-configurable property throws there.
Object.defineProperty(globalThis, '__karuiCloneNative', {
  value: { serialize: ops.cloneSerialize, deserialize: ops.cloneDeserialize },
  enumerable: false,
  writable: false,
  configurable: true,
});
run(boot.userScript, 'karui:renderer-runtime');
delete globalThis.__karuiCloneNative;
for (const [index, script] of boot.pageScripts.entries()) run(script, `page-script-${index}`);
ops.rendererLoaded();

(async () => {
  for (;;) {
    const next = await ops.rendererNext();
    // The window is gone: end this runtime even with timers still pending.
    if (next === null) {
      try {
        page.flushStorage();
      } catch (err) {
        uncaught(err);
      }
      nodeProcess.exit(0);
    }
    try {
      if (next.kind === 'ipc') {
        globalThis.__karuiDeliver(boot.nonce, next.text);
      } else if (next.kind === 'event') {
        ops.rendererDispatching();
        globalThis.__karuiDispatch(next.text);
      } else if (next.kind === 'clipboard') {
        page.clipboardAnswer(next.localId, next.text);
      } else if (next.kind === 'gcHint') {
        ops.gcShrink();
      } else {
        const resolve = pendingProtocol.get(next.localId);
        pendingProtocol.delete(next.localId);
        if (resolve) resolve(new Response(next.body, { status: next.status, headers: next.headers }));
      }
    } catch (err) {
      uncaught(err);
    }
  }
})();
