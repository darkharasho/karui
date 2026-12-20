const path = require('node:path');
const { app, protocol } = require('electron');
const { openTestWindow } = require('../_harness');

protocol.registerSchemesAsPrivileged([
  { scheme: 'test-art', privileges: { standard: true, secure: true, supportFetchAPI: true, corsEnabled: true } },
]);
const cors = { 'access-control-allow-origin': '*' };
app.whenReady().then(async () => {
  protocol.handle('test-art', (request) => {
    const url = new URL(request.url);
    console.log('handler:', request.method, url.host + url.pathname);
    if (url.pathname === '/boom') throw new Error('handler failed');
    return new Response(Uint8Array.of(1, 2, 3), { status: 200, headers: { 'content-type': 'image/png', ...cors } });
  });
  const win = await openTestWindow({ page: path.join(__dirname, 'handle.page.js') });
  win.webContents.on('console-message', (e) => {
    if (e.message === 'page done') app.exit(0);
  });
});
