// `loadFile` of a page that can't be read settles: `did-fail-load`, then a rejection. A page whose
// script can't be read still loads, as in Electron: the load resolves and the page's console
// logs the error.
const path = require('node:path');
const { app, BrowserWindow } = require('electron');

app.whenReady().then(async () => {
  const win = new BrowserWindow({ show: false });
  win.webContents.on('did-fail-load', (_event, code, description, url, isMainFrame) => {
    console.log(`did-fail-load ${code} ${description} ${path.basename(url)} ${isMainFrame}`);
  });
  let logged;
  const consoleError = new Promise((resolve) => {
    logged = resolve;
  });
  win.webContents.on('console-message', (event) => {
    if (event.level === 'error') logged(event.message);
  });
  // A page that isn't there, then one whose script isn't there.
  for (const page of ['missing.html', 'broken.html']) {
    try {
      await win.loadFile(path.join(__dirname, page));
      console.log(`resolved ${page}`);
    } catch (err) {
      console.log(`rejected ${err.message.startsWith('ERR_FILE_NOT_FOUND (-6) loading ')} loading=${win.webContents.isLoading()}`);
    }
  }
  console.log(`console error: ${await consoleError}`);
  app.exit(0);
});
