// rustron-only: Electron's webUtils.getPathForFile throws for anything that is not a real File; the page's files here are the `{name, path, size, type}` objects a file drop carries.
const path = require('node:path');
const { app, ipcMain } = require('electron');
const { openTestWindow } = require('../_harness');

ipcMain.handle('finish', () => {
  setTimeout(() => app.exit(0), 20);
});
app.whenReady().then(() => {
  openTestWindow({ preload: path.join(__dirname, 'get-path-for-file.preload.js'), page: path.join(__dirname, 'get-path-for-file.page.js') });
});
