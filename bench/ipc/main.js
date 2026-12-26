// IPC latency: 1000 sequential `invoke` round trips of a 1 KB object, page to main and back.
// Runs unchanged under Electron and KarUI:
//   electron --no-sandbox bench/ipc          (reference)
//   karui --headless --app-dir bench/ipc     (drop --headless for a window)
const path = require('node:path');
const { app, BrowserWindow, ipcMain } = require('electron');

const payload = { id: 1, name: 'x'.repeat(900), list: [1, 2, 3, 4, 5], nested: { a: true, b: null } };
ipcMain.handle('ping', (_event, value) => ({ ...value, echoed: true }));
ipcMain.handle('payload', () => payload);
ipcMain.handle('done', () => {
  setTimeout(() => app.exit(0), 50);
});

app.whenReady().then(async () => {
  const win = new BrowserWindow({
    show: false,
    width: 600,
    height: 400,
    webPreferences: { preload: path.join(__dirname, 'preload.js'), contextIsolation: true, sandbox: true },
  });
  win.webContents.on('console-message', (...args) => {
    const first = args[0];
    console.log(first && typeof first.message === 'string' ? first.message : args[2]);
  });
  await win.loadFile(path.join(__dirname, 'index.html'));
});
