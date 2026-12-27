// `autoUpdater`, which electron-updater only emits `before-quit-for-update` on.
const { app, autoUpdater } = require('electron');
const { EventEmitter } = require('node:events');

app.whenReady().then(() => {
  console.log(autoUpdater instanceof EventEmitter);
  autoUpdater.on('before-quit-for-update', (...args) => console.log('before-quit-for-update', args.length));
  console.log(autoUpdater.emit('before-quit-for-update'));
  app.exit(0);
});
