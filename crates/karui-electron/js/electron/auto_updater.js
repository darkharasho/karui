'use strict';
// `autoUpdater`: only an emitter. electron-updater, which does the updating, emits
// `before-quit-for-update` on it; Electron's own updater does not work on Linux either.

const EventEmitter = require('node/events');

class AutoUpdater extends EventEmitter {}

module.exports = { autoUpdater: new AutoUpdater() };
