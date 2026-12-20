const path = require('node:path');
const { app, ipcMain } = require('electron');
const { openTestWindow } = require('../_harness');

ipcMain.handle('throws', () => {
  throw new Error('boom');
});
ipcMain.handle('throws-string', () => {
  throw 'plain string';
});
ipcMain.handle('throws-type', () => {
  throw new TypeError('bad type');
});
ipcMain.handle('rejects', async () => {
  throw new Error('async boom');
});
ipcMain.handle('rejects-value', () => Promise.reject(42));
ipcMain.handle('twice', () => 1);
try {
  ipcMain.handle('twice', () => 2);
} catch (err) {
  console.log('second handle:', err.message);
}
ipcMain.handle('finish', () => {
  setTimeout(() => app.exit(0), 20);
});
app.whenReady().then(() => {
  openTestWindow({ preload: path.join(__dirname, 'invoke-errors.preload.js'), page: path.join(__dirname, 'invoke-errors.page.js') });
});
