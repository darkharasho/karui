// rustron-only: Electron's error text differs; the check is that the preload cannot load `fs`
const path = require('node:path');
const { app, ipcMain } = require('electron');
const { openTestWindow } = require('../_harness');

ipcMain.handle('finish', () => {
  setTimeout(() => app.exit(0), 20);
});
app.whenReady().then(() => {
  openTestWindow({ preload: path.join(__dirname, 'require-sandbox.preload.js'), page: path.join(__dirname, 'require-sandbox.page.js') });
});
