// rustron-only: the fake UI answers dialogs from RUSTRON_FAKE_DIALOG
// env: RUSTRON_FAKE_DIALOG={"canceled":false,"filePaths":["/tmp/a.txt"],"filePath":"/tmp/b.txt"}
const { app, dialog, BrowserWindow } = require('electron');

app.whenReady().then(async () => {
  const win = new BrowserWindow({ show: false });
  console.log('open:', JSON.stringify(await dialog.showOpenDialog(win, { properties: ['openFile'] })));
  console.log('open (no window):', JSON.stringify(await dialog.showOpenDialog({ properties: ['openDirectory'] })));
  console.log('save:', JSON.stringify(await dialog.showSaveDialog(win, { defaultPath: 'x.txt' })));
  app.exit(0);
});
