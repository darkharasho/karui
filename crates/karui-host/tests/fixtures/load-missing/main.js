// `loadFile` of a page that can't be read settles: `did-fail-load`, then a rejection.
const path = require('node:path');
const { app, BrowserWindow } = require('electron');

app.whenReady().then(async () => {
  const win = new BrowserWindow({ show: false });
  win.webContents.on('did-fail-load', (_event, code, description, url, isMainFrame) => {
    console.log(`did-fail-load ${code} ${description} ${path.basename(url)} ${isMainFrame}`);
  });
  // A page that isn't there, then one whose script isn't there.
  for (const page of ['missing.html', 'broken.html']) {
    try {
      await win.loadFile(path.join(__dirname, page));
      console.log('resolved');
    } catch (err) {
      console.log(`rejected ${err.message.startsWith('ERR_FILE_NOT_FOUND (-6) loading ')} loading=${win.webContents.isLoading()}`);
    }
  }
  app.exit(0);
});
