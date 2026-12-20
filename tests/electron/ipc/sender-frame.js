const path = require('node:path');
const { app, ipcMain, BrowserWindow } = require('electron');
const { openTestWindow } = require('../_harness');

let win;
ipcMain.handle('check', (event) => {
  console.log('senderFrame is mainFrame:', event.senderFrame === event.sender.mainFrame);
  console.log('fromWebContents is win:', BrowserWindow.fromWebContents(event.sender) === win);
  console.log('sender is win.webContents:', event.sender === win.webContents);
  console.log('frameId type:', typeof event.frameId, 'processId type:', typeof event.processId);
  return 'ok';
});
ipcMain.handle('finish', () => {
  setTimeout(() => app.exit(0), 20);
});
app.whenReady().then(async () => {
  win = await openTestWindow({ preload: path.join(__dirname, 'sender-frame.preload.js'), page: path.join(__dirname, 'sender-frame.page.js') });
});
