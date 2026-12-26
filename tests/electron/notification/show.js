// karui-only: with no notification service, `show` fails with an event, not an exception
// linux-only: a toast on Windows is always supported, and would show on the desktop
// env: DBUS_SESSION_BUS_ADDRESS=unix:path={tmp}/no-bus
const { app, Notification } = require('electron');

app.whenReady().then(() => {
  console.log('isSupported:', Notification.isSupported());
  const n = new Notification({ title: 't', body: 'b' });
  let failures = 0;
  n.on('show', () => console.log('show event'));
  n.on('failed', () => {
    failures += 1;
  });
  n.show();
  console.log('shown without error');
  setTimeout(() => {
    console.log('failed events:', failures);
    app.exit(0);
  }, 1000);
});
