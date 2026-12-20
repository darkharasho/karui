const path = require('node:path');
const { app } = require('electron');
const { openTestWindow } = require('../_harness');

app.whenReady().then(async () => {
  const win = await openTestWindow({ page: path.join(__dirname, 'title.page.js') });
  console.log('getTitle after load:', win.getTitle());
  win.on('page-title-updated', (event, title) => console.log('page-title-updated:', title));
  await new Promise((r) => setTimeout(r, 400));
  console.log('getTitle:', win.getTitle(), win.webContents.getTitle());
  app.exit(0);
});
