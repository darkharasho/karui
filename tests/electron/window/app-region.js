// app-dir: app-region-app
// rustron-only: the app protocol's app-region rewrite (decision D8); Electron has no such property
// host-only: it needs the real page and the app protocol
const path = require('node:path');
const { app, BrowserWindow } = require('electron');

app.whenReady().then(async () => {
  const win = new BrowserWindow({ show: false, frame: false, width: 400, height: 300 });
  win.webContents.on('console-message', (e) => console.log(`[renderer] ${e.message}`));
  await win.loadFile(path.join(__dirname, 'app-region-app', 'index.html'));
  setTimeout(() => app.exit(0), 500);
});
