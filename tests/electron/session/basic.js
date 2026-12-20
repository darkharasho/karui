// rustron-only: partitions share the default session here (Electron gives each its own protocol registry)
const { app, session, protocol } = require('electron');

app.whenReady().then(async () => {
  const s = session.defaultSession;
  console.log('same protocol:', s.protocol === protocol);
  console.log('fromPartition:', session.fromPartition('persist:other') === session.fromPartition('persist:other'));
  s.setUserAgent('Test/1.0');
  console.log('userAgent:', s.getUserAgent());
  console.log('clearCache:', await s.clearCache());
  s.on('will-download', () => {});
  app.exit(0);
});
