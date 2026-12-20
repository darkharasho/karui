const { app, protocol } = require('electron');

app.whenReady().then(() => {
  try {
    protocol.registerSchemesAsPrivileged([{ scheme: 'late-scheme', privileges: { standard: true } }]);
    console.log('no error');
  } catch (err) {
    console.log('error:', err.message);
  }
  protocol.handle('late-scheme', () => new Response('x'));
  console.log('handled:', protocol.isProtocolHandled('late-scheme'));
  protocol.unhandle('late-scheme');
  console.log('after unhandle:', protocol.isProtocolHandled('late-scheme'));
  app.exit(0);
});
