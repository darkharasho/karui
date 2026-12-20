// rustron-only: synthetic input, injected by the host's --test-input flag
// host-args: --test-input {"key":"a","code":"KeyA","ctrl":true}
const path = require('node:path');
const { app } = require('electron');
const { openTestWindow } = require('../_harness');

app.whenReady().then(async () => {
  const win = await openTestWindow({ page: path.join(__dirname, 'keys.page.js') });
  win.webContents.on('before-input-event', (event, input) => {
    console.log('before-input-event:', input.type, input.key, input.code, 'ctrl', input.control, 'shift', input.shift, 'repeat', input.isAutoRepeat);
  });
  setTimeout(() => app.exit(0), 1500);
});
