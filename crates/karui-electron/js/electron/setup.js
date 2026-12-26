'use strict';
// Runs before the main script: describes the process as Electron's main process, starts the pump
// and, once the script's top level has run, asks the UI to start (after telling it about the
// privileged schemes).

const pump = require('electron/pump');
require('electron/app');

const info = internal.ops.appInfo();
const define = (target, key, value) =>
  Object.defineProperty(target, key, { value, enumerable: true, configurable: true, writable: true });
define(process, 'type', 'browser');
define(process, 'resourcesPath', info.resourcesPath);
define(process, 'defaultApp', false);
define(process.versions, 'electron', info.electronVersion);
define(process.versions, 'karui', info.karuiVersion);
// `electron <app-dir>` has the app directory as argv[1], not its main script.
if (info.isApp) process.argv.splice(1, 0, info.appDir);

pump.start();
setImmediate(() => {
  if (pump.schemes.length > 0) pump.send({ type: 'registerSchemes', schemes: pump.schemes });
  pump.send({ type: 'start' });
});
