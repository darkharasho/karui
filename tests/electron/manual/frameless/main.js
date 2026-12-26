// Manual check for frameless windows (not run by any suite):
//   karui --app-dir tests/electron/manual/frameless
// Drag the bar, double-click it to maximize, resize from each edge, type in the input (dead keys,
// IME), copy and paste with another app, and press the file button for the open dialog.
const path = require('node:path');
const { app, BrowserWindow, dialog, ipcMain } = require('electron');

ipcMain.handle('pick', async (event) => {
  const win = BrowserWindow.fromWebContents(event.sender);
  return dialog.showOpenDialog(win, { filters: [{ name: 'Text', extensions: ['txt', 'md'] }], properties: ['openFile'] });
});
app.whenReady().then(() => {
  const win = new BrowserWindow({
    width: 700,
    height: 460,
    minWidth: 400,
    minHeight: 300,
    frame: false,
    show: false,
    webPreferences: { preload: path.join(__dirname, 'preload.js') },
  });
  win.once('ready-to-show', () => win.show());
  win.loadFile(path.join(__dirname, 'index.html'));
  win.on('closed', () => app.quit());
});
