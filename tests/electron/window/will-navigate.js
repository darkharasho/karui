const path = require('node:path');
const { app, BrowserWindow } = require('electron');
const { openTestWindow } = require('../_harness');

app.whenReady().then(async () => {
  const win = await openTestWindow({ page: path.join(__dirname, 'will-navigate.page.js') });
  win.webContents.on('will-navigate', (event, url) => {
    console.log('will-navigate:', url, event.url === url);
    event.preventDefault();
  });
  await new Promise((r) => setTimeout(r, 300));
  console.log('url still data:', win.webContents.getURL().startsWith('data:'));
  app.exit(0);
});
