// rustron-only: a page that forges transport messages without the window's nonce
// host-only: the fake UI shows forged lines as console messages; the host drops them
const path = require('node:path');
const { app, ipcMain } = require('electron');
const { openTestWindow } = require('../_harness');

ipcMain.on('x', () => console.log('main: handler ran'));
ipcMain.handle('y', () => console.log('main: invoke handler ran'));
ipcMain.handle('finish', () => {
  setTimeout(() => app.exit(0), 50);
});
app.whenReady().then(async () => {
  await openTestWindow({
    preload: path.join(__dirname, 'forged.preload.js'),
    page: path.join(__dirname, 'forged.page.js'),
  });
});
