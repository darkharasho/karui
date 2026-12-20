// Baseline for the renderer-runtime cost: one window with an empty page, and it stays open.
//   karui --app-dir bench/empty                 the renderer runtime runs an empty page
//   karui --no-renderer --app-dir bench/empty   same window, no renderer runtime
// bench/ipc is not used for this: it quits as soon as its 1000 invokes finish.
const path = require('node:path');
const { app, BrowserWindow } = require('electron');

app.whenReady().then(async () => {
  const win = new BrowserWindow({ width: 1200, height: 780, backgroundColor: '#0f191d' });
  await win.loadFile(path.join(__dirname, 'index.html'));
});
