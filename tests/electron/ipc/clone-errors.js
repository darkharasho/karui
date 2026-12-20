const path = require('node:path');
const { app, ipcMain } = require('electron');
const { openTestWindow } = require('../_harness');

ipcMain.handle('take', () => 'handler ran');
ipcMain.handle('finish', () => {
  setTimeout(() => app.exit(0), 20);
});
app.whenReady().then(() => {
  openTestWindow({ preload: path.join(__dirname, 'clone-errors.preload.js'), page: path.join(__dirname, 'clone-errors.page.js') });
});
