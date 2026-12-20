// Review Focus 1: a window made with show:false still gets ready-to-show.
const { app, BrowserWindow } = require('electron');
const { openTestWindow } = require('../_harness');

app.whenReady().then(async () => {
  const win = new BrowserWindow({ show: false, width: 300, height: 200 });
  win.once('ready-to-show', () => {
    console.log('ready-to-show; visible:', win.isVisible());
    win.show();
    console.log('after show(); visible:', win.isVisible());
    app.exit(0);
  });
  win.loadURL('data:text/html,<title>t</title><p>hi');
});
