const path = require('node:path');
const { app, ipcMain } = require('electron');
const { openTestWindow } = require('../_harness');

ipcMain.handle('finish', () => {
  setTimeout(() => app.exit(0), 20);
});
app.whenReady().then(async () => {
  const win = await openTestWindow({ preload: path.join(__dirname, 'send-order.preload.js'), page: path.join(__dirname, 'send-order.page.js') });
  // All in one tick, as HML does after load.
  for (let i = 0; i < 100; i++) win.webContents.send('n', i);
});
