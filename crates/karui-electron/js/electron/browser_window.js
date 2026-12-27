'use strict';
// `BrowserWindow`. Setters change the mirror at once and send a command; the UI answers with a
// `windowState` event, which is what raises the events (a state change is an event when the UI
// says so, not when JS asks). The mirror is what the getters read, so JS never waits on the UI.

const EventEmitter = require('node/events');
const pump = require('electron/pump');
const { app } = require('electron/app');
const { makeEvent } = require('electron/event');
const { WebContents } = require('electron/web_contents');

const windows = new Map();
let nextId = 1;

const STATE_EVENTS = [
  ['visible', 'show', 'hide'],
  ['focused', 'focus', 'blur'],
  ['maximized', 'maximize', 'unmaximize'],
  ['minimized', 'minimize', 'restore'],
  ['fullScreen', 'enter-full-screen', 'leave-full-screen'],
];

// Options sent to the UI as they are (primitives only); `webPreferences` and `parent` are
// handled apart.
const PASS_THROUGH = [
  'show',
  'width',
  'height',
  'minWidth',
  'minHeight',
  'maxWidth',
  'maxHeight',
  'x',
  'y',
  'frame',
  'titleBarStyle',
  'backgroundColor',
  'icon',
  'resizable',
  'autoHideMenuBar',
  'transparent',
  'alwaysOnTop',
  'skipTaskbar',
  'fullscreen',
];

class BrowserWindow extends EventEmitter {
  constructor(options = {}) {
    super();
    const prefs = options.webPreferences || {};
    if (prefs.nodeIntegration === true || prefs.contextIsolation === false) {
      throw new Error('KarUI requires contextIsolation and no nodeIntegration');
    }
    if (prefs.sandbox === true && !BrowserWindow._sandboxWarned) {
      BrowserWindow._sandboxWarned = true;
      console.warn('KarUI ignores webPreferences.sandbox in this version (the renderer is not sandboxed)');
    }
    this.id = nextId++;
    this._destroyed = false;
    this._readyShown = false;
    this._title = options.title ?? app.getName();
    this._minSize = [options.minWidth || 0, options.minHeight || 0];
    const bounds = { x: options.x ?? 0, y: options.y ?? 0, width: options.width ?? 800, height: options.height ?? 600 };
    // `_ui` is the state the UI last reported; `_state` is what the getters read.
    this._ui = { bounds, visible: false, focused: false, maximized: false, minimized: false, fullScreen: false };
    this._state = { ...this._ui, bounds: { ...bounds } };
    this.webContents = new WebContents();
    this.webContents.on('-title-changed', (event, title, explicitSet) => this._titleChanged(event, title, explicitSet));
    this.webContents.on('did-finish-load', () => {
      // Review Focus 1: at the latest right after did-finish-load.
      setImmediate(() => this._readyToShow());
    });
    windows.set(this.id, this);
    const sent = { title: this._title };
    for (const key of PASS_THROUGH) if (options[key] !== undefined) sent[key] = options[key];
    if (options.parent && !options.parent.isDestroyed()) sent.parentId = options.parent.id;
    pump.send({
      type: 'createWindow',
      id: this.id,
      webContentsId: this.webContents.id,
      options: sent,
      preload: typeof prefs.preload === 'string' ? prefs.preload : undefined,
    });
  }

  _check() {
    if (this._destroyed) throw new Error('Object has been destroyed');
  }

  _command(op) {
    pump.send({ type: 'windowOp', id: this.id, op });
  }

  _readyToShow() {
    if (this._readyShown || this._destroyed) return;
    this._readyShown = true;
    this.emit('ready-to-show');
  }

  _titleChanged(event, title, explicitSet) {
    // page-title-updated(event, title, explicitSet): the window title follows unless prevented.
    this.emit('page-title-updated', event, title, explicitSet);
    if (!event.defaultPrevented && !this._destroyed) this.setTitle(title);
  }

  // The UI's report of the window: raise the events for what changed.
  _applyState(next) {
    const before = this._ui;
    this._ui = { ...next, bounds: { ...next.bounds } };
    this._state = { ...next, bounds: { ...next.bounds } };
    for (const [key, on, off] of STATE_EVENTS) {
      if (before[key] !== next[key]) this.emit(next[key] ? on : off);
    }
    if (before.bounds.width !== next.bounds.width || before.bounds.height !== next.bounds.height) this.emit('resize');
    if (before.bounds.x !== next.bounds.x || before.bounds.y !== next.bounds.y) this.emit('move');
  }

  // Ask to close: `close` can be prevented; otherwise the window is destroyed.
  close() {
    this._check();
    const event = makeEvent();
    this.emit('close', event);
    if (!event.defaultPrevented) this._finalize();
  }

  destroy() {
    this._check();
    this._finalize();
  }

  _finalize() {
    if (this._destroyed) return;
    this._destroyed = true;
    windows.delete(this.id);
    this._command('destroy');
    this.webContents._destroy();
    this.emit('closed');
    if (windows.size === 0 && !app._quitting) app._windowsAllClosed();
  }

  isDestroyed() {
    return this._destroyed;
  }

  loadURL(url) {
    this._check();
    return this.webContents.loadURL(url);
  }

  loadFile(file) {
    this._check();
    const path = require('node/path');
    // A file: URL by hand (node:url pulls in modules the runtime doesn't have).
    let name = path.resolve(String(file)).split(path.sep).join('/');
    if (!name.startsWith('/')) name = `/${name}`;
    const encoded = name.split('/').map((part) => encodeURIComponent(part).replace(/%3A/gi, ':')).join('/');
    return this.webContents.loadURL(`file://${encoded}`);
  }

  // Visibility and focus.
  show() {
    this._check();
    this._state.visible = true;
    this._state.focused = true;
    this._command('show');
  }

  showInactive() {
    this._check();
    this._state.visible = true;
    this._command('show');
  }

  hide() {
    this._check();
    this._state.visible = false;
    this._state.focused = false;
    this._command('hide');
  }

  focus() {
    this._check();
    this._state.focused = true;
    this._command('focus');
  }

  blur() {
    this._check();
    this._state.focused = false;
    this._command('blur');
  }

  isVisible() {
    this._check();
    return this._state.visible;
  }

  isFocused() {
    this._check();
    return this._state.focused;
  }

  // State changes.
  minimize() {
    this._check();
    this._state.minimized = true;
    this._command('minimize');
  }

  maximize() {
    this._check();
    this._state.maximized = true;
    this._command('maximize');
  }

  unmaximize() {
    this._check();
    this._state.maximized = false;
    this._command('unmaximize');
  }

  restore() {
    this._check();
    if (this._state.minimized) this._state.minimized = false;
    else this._state.maximized = false;
    this._command('restore');
  }

  setFullScreen(on) {
    this._check();
    this._state.fullScreen = Boolean(on);
    pump.send({ type: 'setFullScreen', id: this.id, on: Boolean(on) });
  }

  isMinimized() {
    this._check();
    return this._state.minimized;
  }

  isMaximized() {
    this._check();
    return this._state.maximized;
  }

  isFullScreen() {
    this._check();
    return this._state.fullScreen;
  }

  // Title and size.
  setTitle(title) {
    this._check();
    this._title = String(title);
    pump.send({ type: 'setTitle', id: this.id, title: this._title });
  }

  getTitle() {
    this._check();
    return this._title;
  }

  getBounds() {
    this._check();
    return { ...this._state.bounds };
  }

  setBounds(bounds) {
    this._check();
    this._state.bounds = { ...this._state.bounds, ...bounds };
    pump.send({ type: 'setBounds', id: this.id, bounds: this._state.bounds });
  }

  getSize() {
    this._check();
    return [this._state.bounds.width, this._state.bounds.height];
  }

  setMinimumSize(width, height) {
    this._check();
    this._minSize = [width, height];
    pump.send({ type: 'setMinimumSize', id: this.id, width, height });
  }

  getMinimumSize() {
    this._check();
    return [...this._minSize];
  }

  static getAllWindows() {
    return [...windows.values()];
  }

  static getFocusedWindow() {
    for (const win of windows.values()) if (win._state.focused) return win;
    return null;
  }

  static fromId(id) {
    return windows.get(id) || null;
  }

  static fromWebContents(wc) {
    for (const win of windows.values()) if (win.webContents === wc) return win;
    return null;
  }
}

function forWindow(id, fn) {
  const win = windows.get(id);
  if (win) fn(win);
}

pump.on('windowState', (e) => {
  forWindow(e.id, (win) => win._applyState(e));
});
pump.on('closeRequested', (e) => {
  forWindow(e.id, (win) => win.close());
});
pump.on('closed', (e) => {
  forWindow(e.id, (win) => win._finalize());
});
pump.on('firstFrame', (e) => {
  for (const win of windows.values()) if (win.webContents.id === e.webContentsId) win._readyToShow();
});

// app.quit(): close every window; a window that refuses cancels the quit.
app._closeAllWindows = () => {
  for (const win of [...windows.values()]) {
    if (!win.isDestroyed()) win.close();
  }
  return Promise.resolve(windows.size === 0);
};

module.exports = { BrowserWindow };
