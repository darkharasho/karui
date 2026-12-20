// Review Focus 5: closing the last window with no window-all-closed listener quits the app.
const { app, BrowserWindow } = require('electron');

process.on('exit', (code) => console.log('process exit', code));
app.on('before-quit', () => console.log('before-quit'));
app.on('will-quit', () => console.log('will-quit'));
app.on('quit', (event, code) => console.log('quit', code));
app.whenReady().then(async () => {
  const win = new BrowserWindow({ show: false });
  win.on('closed', () => console.log('closed'));
  await win.loadURL('data:text/html,<p>x');
  win.close();
});
