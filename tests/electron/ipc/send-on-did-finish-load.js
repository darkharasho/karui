const path = require('node:path');
const { app, ipcMain } = require('electron');
const { openTestWindow } = require('../_harness');

ipcMain.handle('finish', () => {
  setTimeout(() => app.exit(0), 20);
});
app.whenReady().then(() => {
  // Sent from did-finish-load, before the page subscribes (it waits 100 ms).
  const { BrowserWindow } = require('electron');
  const make = openTestWindow({ preload: path.join(__dirname, 'send-on-did-finish-load.preload.js'), page: path.join(__dirname, 'send-on-did-finish-load.page.js') });
  const wait = setInterval(() => {
    const [win] = BrowserWindow.getAllWindows();
    if (!win) return;
    clearInterval(wait);
    win.webContents.on('did-finish-load', () => {
      win.webContents.send('early', 'first', 1);
      win.webContents.send('early', 'second', 2);
    });
  }, 1);
  make.catch((err) => console.log('failed', err));
});
