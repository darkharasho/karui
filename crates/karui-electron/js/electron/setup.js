'use strict';
// Runs before the main script: describes the process as Electron's main process, starts the pump
// and, once the script's top level has run, asks the UI to start (after telling it about the
// privileged schemes).

const pump = require('electron/pump');
require('electron/app');
if (process.platform === 'linux') require('electron/updater_spawn');

const info = internal.ops.appInfo();
const define = (target, key, value) =>
  Object.defineProperty(target, key, { value, enumerable: true, configurable: true, writable: true });
define(process, 'type', 'browser');
define(process, 'resourcesPath', info.resourcesPath);
// Packaged Electron has no `defaultApp` at all.
if (!info.packaged) define(process, 'defaultApp', false);
define(process.versions, 'electron', info.electronVersion);
define(process.versions, 'karui', info.karuiVersion);
// `electron <app-dir> a b` has argv `[electron, <app-dir>, a, b]`: the app directory stands where
// Node puts the main script. A packaged app has nothing there: `[exe, a, b]`.
if (info.isApp) require('internal/process').setMainArgument(info.packaged ? null : info.appDir);

pump.start();
setImmediate(() => {
  if (pump.schemes.length > 0) pump.send({ type: 'registerSchemes', schemes: pump.schemes });
  pump.send({ type: 'start' });
});
