const path = require('node:path');
const { app, ipcMain, BrowserWindow } = require('electron');
const { openTestWindow } = require('../_harness');

app.whenReady().then(async () => {
  const win = await openTestWindow({ page: path.join(__dirname, 'open-handler.page.js') });
  win.webContents.setWindowOpenHandler((details) => {
    console.log('open handler:', details.url);
    return { action: 'deny' };
  });
  await new Promise((r) => setTimeout(r, 300));
  console.log('windows:', BrowserWindow.getAllWindows().length);
  app.exit(0);
});
