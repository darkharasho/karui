'use strict';
// Runs in a fake renderer's runtime before anything else: turns the runtime into a page. `window`
// is the global object, `console` posts to the UI, Node's `process` and `Buffer` are removed from
// the global scope, then the renderer user script and the page's scripts run, and a loop hands the
// messages the UI sends to the page's `__rustronDeliver`.

const { ops } = internal;
const util = require('internal/loader').requireBuiltin('util');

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
const documentObject = {};
let documentTitle = boot.title === null ? '' : boot.title;
Object.defineProperty(documentObject, 'title', {
  get: () => documentTitle,
  set(value) {
    documentTitle = String(value);
    ops.rendererTitle(documentTitle);
  },
  enumerable: true,
  configurable: true,
});
define('document', documentObject);
// The fake page stays on its own document: assigning a URL only asks the UI whether it may go.
const pageLocation = {
  protocol: 'data:',
  get href() {
    return 'data:text/html';
  },
  set href(url) {
    ops.rendererNavigate(new URL(String(url), 'https://invalid.invalid/').href);
  },
  assign(url) {
    this.href = url;
  },
  replace(url) {
    this.href = url;
  },
};
define('location', pageLocation);
// A fake page never gets a window back.
define('open', (url = '', name = '', features = '') => {
  ops.rendererOpen(new URL(String(url), 'https://invalid.invalid/').href, String(name), String(features));
  return null;
});

// A page has no Node.
delete globalThis.process;
delete globalThis.Buffer;
delete globalThis.global;

// fetch() of a scheme only the UI knows (a protocol the app handles) goes through the UI.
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

function run(source, name) {
  try {
    ops.compileFunction(source, name, []).call(globalThis);
  } catch (err) {
    ops.rendererConsole('error', `Uncaught ${err && err.stack ? err.stack : String(err)}`);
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
run(boot.userScript, 'rustron:renderer-runtime');
delete globalThis.__karuiCloneNative;
for (const [index, script] of boot.pageScripts.entries()) run(script, `page-script-${index}`);
ops.rendererLoaded();

(async () => {
  for (;;) {
    const next = await ops.rendererNext();
    if (next === null) return;
    if (typeof next === 'object') {
      const resolve = pendingProtocol.get(next.requestId);
      pendingProtocol.delete(next.requestId);
      if (resolve) resolve(new Response(next.body, { status: next.status, headers: next.headers }));
      continue;
    }
    const text = next;
    try {
      globalThis.__rustronDeliver(boot.nonce, text);
    } catch (err) {
      ops.rendererConsole('error', `Uncaught ${err && err.stack ? err.stack : String(err)}`);
    }
  }
})();
void nodeProcess;
