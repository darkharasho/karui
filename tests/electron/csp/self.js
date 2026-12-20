// app-dir: self-app
// rustron-only: the page is served by Rustron's app protocol (D6); Electron loads it from file://
// A page with HML's exact CSP and a module script: it passes only when 'self' matches app: URLs.
const path = require('node:path');
const { app, BrowserWindow } = require('electron');

app.whenReady().then(async () => {
  const win = new BrowserWindow({ show: false, width: 400, height: 300 });
  win.webContents.on('console-message', (...args) => {
    const first = args[0];
    console.log(`[renderer] ${first && typeof first.message === 'string' ? first.message : args[2]}`);
  });
  await win.loadFile(path.join(__dirname, 'self-app', 'index.html'));
  await new Promise((r) => setTimeout(r, 500));
  app.exit(0);
});
