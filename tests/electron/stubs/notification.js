// rustron-only: D10, notifications are unsupported in M3
const { app, Notification } = require('electron');

app.whenReady().then(() => {
  console.log('isSupported:', Notification.isSupported());
  const n = new Notification({ title: 't', body: 'b' });
  n.on('show', () => console.log('show event'));
  n.show();
  console.log('shown without error');
  app.exit(0);
});
