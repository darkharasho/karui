const { app, BrowserWindow } = require('electron');

app.on('window-all-closed', () => {});
app.whenReady().then(async () => {
  const win = new BrowserWindow({ show: false });
  let attempts = 0;
  win.on('close', (event) => {
    attempts++;
    console.log('close', attempts);
    if (attempts === 1) event.preventDefault();
  });
  win.on('closed', () => console.log('closed; isDestroyed:', win.isDestroyed()));
  await win.loadURL('data:text/html,<p>x');
  win.close();
  console.log('after first close(); isDestroyed:', win.isDestroyed());
  win.close();
  await new Promise((r) => setTimeout(r, 100));
  console.log('isDestroyed:', win.isDestroyed());
  try {
    win.getTitle();
  } catch (err) {
    console.log('getTitle:', err.message);
  }
  try {
    win.webContents.getURL();
  } catch (err) {
    console.log('webContents.getURL:', err.message);
  }
  app.exit(0);
});
