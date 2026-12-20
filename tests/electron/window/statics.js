const { app, BrowserWindow } = require('electron');

app.whenReady().then(async () => {
  const w1 = new BrowserWindow({ show: false });
  const w2 = new BrowserWindow({ show: false });
  console.log('count:', BrowserWindow.getAllWindows().length);
  console.log('ids:', w1.id, w2.id, 'webContents ids:', w1.webContents.id, w2.webContents.id);
  console.log('fromWebContents(w2):', BrowserWindow.fromWebContents(w2.webContents) === w2);
  console.log('fromId(1):', BrowserWindow.fromId(1) === w1);
  console.log('fromId(99):', BrowserWindow.fromId(99));
  w1.destroy();
  console.log('after destroy:', BrowserWindow.getAllWindows().length, w1.isDestroyed(), w2.isDestroyed());
  console.log('focused:', BrowserWindow.getFocusedWindow());
  app.exit(0);
});
