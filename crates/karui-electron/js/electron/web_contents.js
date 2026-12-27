'use strict';
// `webContents`: one per window. Events come from the UI (`pump.on`), commands go back through
// `pump.send`. IPC messages from the page arrive as `ipc` events carrying wire text.

const EventEmitter = require('node/events');
const pump = require('electron/pump');
const { createWire } = require('shared/wire');
const { makeEvent } = require('electron/event');

const { ops } = internal;
const wire = createWire({ serialize: ops.cloneSerialize, deserialize: ops.cloneDeserialize });

const registry = new Map();
let nextId = 1;
let devToolsWarned = false;

class WebContents extends EventEmitter {
  constructor() {
    super();
    this.id = nextId++;
    this._url = '';
    // What getTitle() returns, and the title the page gave itself ('' for none).
    this._title = '';
    this._pageTitle = '';
    this._loading = false;
    this._destroyed = false;
    this._openHandler = null;
    this._pid = 0;
    // The one frame of a window (subframes are not tracked).
    this.mainFrame = Object.freeze({ processId: 1, routingId: this.id, frameTreeNodeId: this.id });
    registry.set(this.id, this);
  }

  _check() {
    if (this._destroyed) throw new Error('Object has been destroyed');
  }

  isDestroyed() {
    return this._destroyed;
  }

  _destroy() {
    this._destroyed = true;
    registry.delete(this.id);
  }

  getURL() {
    this._check();
    return this._url;
  }

  getTitle() {
    this._check();
    return this._title;
  }

  isLoading() {
    this._check();
    return this._loading;
  }

  // Resolves when the page has finished loading, rejects when it can't be loaded.
  loadURL(url) {
    this._check();
    this._url = String(url);
    const done = new Promise((resolve, reject) => {
      const finished = () => {
        this.off('did-fail-load', failed);
        resolve();
      };
      const failed = (_event, code, description, validatedURL) => {
        this.off('did-finish-load', finished);
        const err = new Error(`${description} (${code}) loading '${validatedURL}'`);
        reject(Object.assign(err, { errno: code, code: description, url: validatedURL }));
      };
      this.once('did-finish-load', finished);
      this.once('did-fail-load', failed);
    });
    pump.send({ type: 'loadUrl', webContentsId: this.id, url: this._url });
    return done;
  }

  reload() {
    this._check();
    if (this._url) pump.send({ type: 'loadUrl', webContentsId: this.id, url: this._url });
  }

  // `send(channel, ...args)`: the page's `ipcRenderer.on(channel, ...)`.
  send(channel, ...args) {
    this._check();
    const payload = wire.encode({ k: 'event', channel: String(channel), args });
    pump.send({ type: 'ipcSend', webContentsId: this.id, payload });
  }

  // Sends a codec message (a reply) without checking arguments.
  _post(message) {
    if (this._destroyed) return;
    pump.send({ type: 'ipcSend', webContentsId: this.id, payload: wire.encode(message) });
  }

  _edit(command) {
    this._check();
    pump.send({ type: 'editCommand', webContentsId: this.id, command });
  }

  cut() {
    this._edit('cut');
  }

  copy() {
    this._edit('copy');
  }

  paste() {
    this._edit('paste');
  }

  selectAll() {
    this._edit('selectAll');
  }

  // `handler(details) -> { action: 'allow' | 'deny', overrideBrowserWindowOptions? }`.
  setWindowOpenHandler(handler) {
    this._check();
    this._openHandler = typeof handler === 'function' ? handler : null;
  }

  isDevToolsOpened() {
    this._check();
    return false;
  }

  openDevTools() {
    this._check();
    if (!devToolsWarned) {
      devToolsWarned = true;
      console.warn('webContents.openDevTools() is not supported by KarUI');
    }
  }

  closeDevTools() {
    this._check();
  }

  // The renderer's OS process id, or 0 while there is none (the host reports it).
  getOSProcessId() {
    this._check();
    return this._pid;
  }
}

function fromId(id) {
  return registry.get(id);
}

function navigationEvent(url) {
  const event = makeEvent();
  event.url = url;
  event.isMainFrame = true;
  event.isSameDocument = false;
  return event;
}

const fileName = (url) => url.replace(/[?#].*$/, '').split('/').pop();

// What a page with no title of its own is called: a file's name, or the URL.
function titleFromUrl(url) {
  if (!url.startsWith('file:')) return url;
  const name = fileName(url);
  try {
    return decodeURIComponent(name);
  } catch {
    return name;
  }
}

pump.on('didStartLoading', (e) => {
  const wc = registry.get(e.webContentsId);
  if (!wc) return;
  wc._loading = true;
  wc._pageTitle = '';
  wc.emit('did-start-loading');
});
pump.on('domReady', (e) => {
  const wc = registry.get(e.webContentsId);
  if (!wc) return;
  // No event: the window keeps its title.
  if (wc._pageTitle === '') wc._title = titleFromUrl(wc._url);
  wc.emit('dom-ready');
});
pump.on('didFinishLoad', (e) => {
  const wc = registry.get(e.webContentsId);
  if (!wc) return;
  wc._loading = false;
  wc.emit('did-finish-load');
});
pump.on('didFailLoad', (e) => {
  const wc = registry.get(e.webContentsId);
  if (!wc) return;
  wc._loading = false;
  wc.emit('did-fail-load', makeEvent(), e.errorCode, e.errorDescription, e.url, true);
});
pump.on('titleChanged', (e) => {
  const wc = registry.get(e.webContentsId);
  if (!wc) return;
  // As document.title reads: no white space around it, single spaces in it.
  const title = e.title.replace(/[\t\n\f\r ]+/g, ' ').replace(/^ | $/g, '');
  if (title === wc._pageTitle) return;
  wc._pageTitle = title;
  wc._title = title || titleFromUrl(wc._url);
  // Only a file that loses its title is reported by its name (still escaped), as not explicitly set.
  const explicitSet = title !== '' || !wc._url.startsWith('file:');
  const reported = explicitSet ? title : fileName(wc._url);
  // Electron's page-title-updated is emitted on the window first (browser_window.js listens to
  // this event); it sets the title unless prevented.
  wc.emit('-title-changed', makeEvent(), reported, explicitSet);
  wc.emit('page-title-updated', makeEvent(), reported, explicitSet);
});
pump.on('consoleMessage', (e) => {
  const wc = registry.get(e.webContentsId);
  if (!wc) return;
  // Electron 35+: one event object carrying the message.
  wc.emit('console-message', { level: e.level, message: e.message, lineNumber: 0, sourceId: '' });
});
pump.on('beforeInput', (e) => {
  const wc = registry.get(e.webContentsId);
  if (!wc) return;
  // Emitted after the key reached the page: preventDefault() has no effect.
  wc.emit('before-input-event', makeEvent(), e.input);
});
pump.on('rendererGone', (e) => {
  const wc = registry.get(e.webContentsId);
  if (!wc) return;
  wc.emit('render-process-gone', makeEvent(), { reason: e.reason, exitCode: e.exitCode });
});
pump.on('navigation', (e) => {
  const wc = registry.get(e.webContentsId);
  if (!wc) {
    pump.send({ type: 'navigationReply', requestId: e.requestId, allow: true });
    return;
  }
  const event = navigationEvent(e.url);
  wc.emit('will-frame-navigate', event, e.url, false, true, 0, wc.mainFrame.routingId);
  if (!event.defaultPrevented) wc.emit('will-navigate', event, e.url, false, true, 0, wc.mainFrame.routingId);
  pump.send({ type: 'navigationReply', requestId: e.requestId, allow: !event.defaultPrevented });
  if (!event.defaultPrevented) wc._url = e.url;
});
pump.on('windowOpen', (e) => {
  const wc = registry.get(e.webContentsId);
  if (!wc) {
    pump.send({ type: 'windowOpenReply', requestId: e.requestId, allow: false });
    return;
  }
  const details = {
    url: e.url,
    frameName: e.frameName,
    features: e.features,
    disposition: 'new-window',
    referrer: { url: wc._url, policy: 'strict-origin-when-cross-origin' },
    postBody: undefined,
  };
  let result = { action: 'allow' };
  if (wc._openHandler) {
    try {
      result = wc._openHandler(details) || { action: 'deny' };
    } catch (err) {
      console.error('Error occurred in the window open handler:', err);
      result = { action: 'deny' };
    }
  }
  const allow = result.action === 'allow';
  pump.send({ type: 'windowOpenReply', requestId: e.requestId, allow });
  if (allow) {
    const { BrowserWindow } = require('electron/browser_window');
    const child = new BrowserWindow({ ...(result.overrideBrowserWindowOptions || {}) });
    // A page that can't be loaded is reported by `did-fail-load`; nobody awaits this one.
    child.loadURL(e.url).catch(() => {});
    wc.emit('did-create-window', child, details);
  }
});
pump.on('ipc', (e) => {
  const wc = registry.get(e.webContentsId);
  if (!wc) return;
  // Plain-text posts of the renderer runtime (the host handles them; the fake UI passes them on).
  if (e.payload === 'hello' || e.payload === 'drag' || e.payload === 'toggleMaximize') return;
  let message;
  try {
    message = wire.decode(e.payload);
  } catch (err) {
    process.emitWarning(`dropped an undecodable IPC message from webContents ${wc.id}`);
    return;
  }
  require('electron/ipc_main').ipcMain._dispatch(wc, message);
});

module.exports = { WebContents, fromId };
