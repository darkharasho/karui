const path = require('node:path');
const { app, ipcMain } = require('electron');
const { openTestWindow } = require('../_harness');
const describe = require('../_describe');

ipcMain.handle('echo', (event, ...args) => {
  console.log('main got', describe(args));
  return { n: 1, when: new Date(0), bytes: Uint8Array.of(1, 2), m: new Map([[1, 'a']]), s: new Set(['x']), u: undefined, big: 5n, neg0: -0, nan: NaN };
});
ipcMain.handle('finish', () => {
  setTimeout(() => app.exit(0), 20);
});
app.whenReady().then(() => {
  openTestWindow({ preload: path.join(__dirname, 'invoke.preload.js'), page: path.join(__dirname, 'invoke.page.js') });
});
