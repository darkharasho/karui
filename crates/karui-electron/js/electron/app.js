'use strict';
// `electron.app`: the lifecycle, paths and metadata.

const EventEmitter = require('node/events');
const pathModule = require('node/path');
const { requireBuiltin } = require('internal/loader');
const pump = require('electron/pump');
const { makeEvent } = require('electron/event');

const { ops } = internal;
const info = ops.appInfo();

// Where `getPath` looks first; `setPath` writes here. `userData` and what hangs off it are
// derived until set.
const overrides = new Map();
let name = info.name;

function derived(key) {
  const join = (...parts) => pathModule.join(...parts);
  switch (key) {
    case 'home':
      return info.home;
    case 'appData':
      return info.appData;
    case 'userData':
      return join(getPath('appData'), name);
    case 'sessionData':
      return getPath('userData');
    case 'temp':
      return info.temp;
    case 'exe':
    case 'module':
      return info.execPath;
    case 'desktop':
      return info.desktop;
    case 'documents':
      return info.documents;
    case 'downloads':
      return info.downloads;
    case 'logs':
      return join(getPath('userData'), 'logs');
    case 'crashDumps':
      return join(getPath('userData'), info.windows ? 'Crashpad' : 'Crashpad');
    default:
      return undefined;
  }
}

function getPath(key) {
  if (typeof key !== 'string') throw new TypeError('Failed to get path');
  if (overrides.has(key)) return overrides.get(key);
  const value = derived(key);
  if (value === undefined) throw new Error(`Failed to get '${key}' path`);
  return value;
}

class App extends EventEmitter {
  constructor() {
    super();
    this._ready = false;
    this._quitting = false;
    this._readyPromise = new Promise((resolve) => {
      this._resolveReady = resolve;
    });
    // Set by browser_window.js: closes every window, resolving to false if one refused.
    this._closeAllWindows = () => Promise.resolve(true);
    this.isPackaged = info.packaged;
    // Electron has `app.dock` on macOS only.
    if (process.platform === 'darwin') this.dock = { setIcon() {}, hide() {}, show() {} };
  }

  whenReady() {
    return this._readyPromise;
  }

  isReady() {
    return this._ready;
  }

  // Emits `before-quit`, closes the windows, emits `will-quit`, then `quit`, and ends the process
  // with code 0. Any `preventDefault()` stops it.
  quit() {
    if (this._quitting) return;
    this._quitting = true;
    const before = makeEvent();
    this.emit('before-quit', before);
    if (before.defaultPrevented) {
      this._quitting = false;
      return;
    }
    this._closeAllWindows().then((closed) => {
      if (!closed) {
        this._quitting = false;
        return;
      }
      const will = makeEvent();
      this.emit('will-quit', will);
      if (will.defaultPrevented) {
        this._quitting = false;
        return;
      }
      this._finish(0);
    });
  }

  // Starts a process that waits for this one to end, however it does, and then becomes the app
  // again (src/relaunch.rs): with this one's arguments, or with `args`; as `execPath`, or as the
  // AppImage a packaged app is in. Each call starts one.
  relaunch(options) {
    const { execPath, args } = options ?? {};
    const isGiven = typeof execPath === 'string' || Array.isArray(args);
    const program = typeof execPath === 'string' && execPath !== '' ? execPath : info.startExe;
    const list = isGiven ? (args ?? []).map(String) : info.startArgs;
    const { spawn } = requireBuiltin('child_process');
    const child = spawn(info.hostExe, [program, ...list], {
      detached: true,
      stdio: 'ignore',
      env: { ...process.env, [info.relaunchVariable]: String(process.pid) },
    });
    child.on('error', (err) => console.error(`KarUI: app.relaunch: ${err.message}`));
    child.unref();
    return child.pid !== undefined;
  }

  // Ends the process at once, without `before-quit` or `will-quit`. A new instance waits until
  // the process has done its last writes.
  exit(code = 0) {
    if (this._lockHeld) {
      this._lockHeld = false;
      ops.instanceQuit();
    }
    pump.send({ type: 'quit', code });
    process.exit(code);
  }

  // Electron runs the process's 'exit' listeners, then emits `quit`. They may take long, and the
  // app answers nobody any more. On Linux whoever is started from now on waits for it to end and is
  // the app next; elsewhere only the lock itself keeps them out.
  _finish(code) {
    if (this._lockHeld && process.platform === 'linux') ops.instanceQuit();
    process.exitCode = code;
    if (!process._exiting) {
      process._exiting = true;
      process.emit('exit', code);
    }
    this.emit('quit', makeEvent(), code);
    this.exit(code);
  }

  // Called by browser_window.js when the last window is gone.
  _windowsAllClosed() {
    if (this.listenerCount('window-all-closed') === 0) this.quit();
    else this.emit('window-all-closed');
  }

  _markReady() {
    this._ready = true;
    this.emit('ready', {}, {});
    this._resolveReady();
  }

  getName() {
    return name;
  }

  setName(value) {
    name = String(value);
  }

  getVersion() {
    return info.version;
  }

  getAppPath() {
    return info.appDir;
  }

  getPath(key) {
    return getPath(key);
  }

  setPath(key, value) {
    if (typeof key !== 'string' || typeof value !== 'string') throw new TypeError('Invalid arguments');
    if (!pathModule.isAbsolute(value)) throw new Error('path must be absolute');
    if (derived(key) === undefined && !overrides.has(key)) throw new Error(`Failed to set '${key}' path`);
    overrides.set(key, value);
  }

  getLocale() {
    return info.locale;
  }

  // The lock: a Unix socket in userData (Linux), or a file there naming a loopback port and a
  // token (Windows). The first instance listens and gets `second-instance`; a later one tells it
  // and gets `false`. On Linux that includes one that runs on Electron.
  requestSingleInstanceLock(additionalData) {
    if (this._lockHeld) return true;
    const userData = getPath('userData');
    const endpoint = pathModule.join(userData, 'KaruiSingleton');
    const payload = JSON.stringify({ argv: process.argv, cwd: process.cwd(), additionalData: additionalData ?? {} });
    const acquired = ops.instanceLock(endpoint, payload);
    if (acquired) {
      this._lockHeld = true;
      this._watchLock(ops.instanceAccept);
      this._watchLock(ops.instanceAcceptElectron);
    }
    return acquired;
  }

  async _watchLock(accept) {
    for (;;) {
      const text = await accept();
      if (text === null) return;
      try {
        const { argv, cwd, additionalData } = JSON.parse(text);
        this.emit('second-instance', makeEvent(), argv, cwd, additionalData);
      } catch (err) {
        process.nextTick(() => {
          throw err;
        });
      }
    }
  }

  hasSingleInstanceLock() {
    return Boolean(this._lockHeld);
  }

  releaseSingleInstanceLock() {
    if (!this._lockHeld) return;
    this._lockHeld = false;
    ops.instanceRelease();
  }

  // Windows registers the scheme for the current user, Linux with a desktop file and
  // mimeapps.list; elsewhere these report false. An unpackaged KarUI app is started as
  // `karui --app-dir <dir>`, so that is its default argument list; a packaged one needs none.
  // The default program is `execPath`, or the AppImage a packaged app is in.
  setAsDefaultProtocolClient(scheme, exe, args) {
    const [command, list] = this._protocolCommand(exe, args);
    return ops.deepLinkSet(String(scheme), command, list, name);
  }

  isDefaultProtocolClient(scheme, exe, args) {
    const [command, list] = this._protocolCommand(exe, args);
    return ops.deepLinkIsSet(String(scheme), command, list, name);
  }

  // Takes the scheme away only when it opens this app (Windows: the stored command is exactly
  // the one setAsDefaultProtocolClient writes for `exe` and `args`), as Electron does.
  removeAsDefaultProtocolClient(scheme, exe, args) {
    const [command, list] = this._protocolCommand(exe, args);
    return ops.deepLinkRemove(String(scheme), command, list, name);
  }

  _protocolCommand(exe, args) {
    const appArgs = info.packaged ? [] : ['--app-dir', info.appDir];
    const list = Array.isArray(args) ? args.map(String) : appArgs;
    return [exe ? String(exe) : info.startExe, list];
  }

  // Windows: the id taskbar grouping and notifications use. Elsewhere nothing happens.
  setAppUserModelId(id) {
    if (!info.windows) return;
    this._appUserModelId = String(id);
    ops.notificationSetAppId(this._appUserModelId);
  }
}

const app = new App();
pump.on('ready', () => app._markReady());

module.exports = { app };
