'use strict';
// `require('electron')`: each API is loaded when first read.

const lazy = {
  app: () => require('electron/app').app,
  ipcMain: () => require('electron/ipc_main').ipcMain,
  BrowserWindow: () => require('electron/browser_window').BrowserWindow,
  protocol: () => require('electron/protocol').protocol,
  session: () => require('electron/session').session,
  shell: () => require('electron/shell').shell,
  dialog: () => require('electron/dialog').dialog,
  nativeImage: () => require('electron/native_image').nativeImage,
  Notification: () => require('electron/notification').Notification,
  safeStorage: () => require('electron/safe_storage').safeStorage,
  net: () => require('electron/net').net,
  autoUpdater: () => require('electron/auto_updater').autoUpdater,
};

for (const name of Object.keys(lazy)) {
  Object.defineProperty(module.exports, name, {
    enumerable: true,
    configurable: true,
    get() {
      const value = lazy[name]();
      Object.defineProperty(module.exports, name, { value, enumerable: true, configurable: true, writable: true });
      return value;
    },
  });
}
