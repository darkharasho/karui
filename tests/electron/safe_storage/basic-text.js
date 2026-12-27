// linux-only: Windows has one key store, which works (safe_storage_windows.rs)
// env: XDG_CURRENT_DESKTOP=LXQt
// env: DBUS_SESSION_BUS_ADDRESS=unix:path=/nonexistent
const { app, safeStorage } = require('electron');

app.whenReady().then(() => {
  console.log('available:', safeStorage.isEncryptionAvailable());
  console.log('backend:', safeStorage.getSelectedStorageBackend());
  try {
    safeStorage.encryptString('secret');
  } catch (err) {
    console.log('encrypt:', err.message);
  }
  try {
    safeStorage.decryptString(Buffer.from('x'));
  } catch (err) {
    console.log('decrypt:', err.message);
  }
  app.exit(0);
});
