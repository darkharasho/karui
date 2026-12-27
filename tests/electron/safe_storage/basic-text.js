// karui-only: Electron says "ciphertext" in the last error
// env: XDG_CURRENT_DESKTOP=LXQt
// env: DBUS_SESSION_BUS_ADDRESS=unix:path=/nonexistent
const { app, safeStorage } = require('electron');

app.whenReady().then(() => {
  console.log('available:', safeStorage.isEncryptionAvailable());
  // Electron documents getSelectedStorageBackend() as Linux-only (`@platform linux`), so the other
  // platforms don't call it; they print what the recorded Linux output has.
  console.log('backend:', process.platform === 'linux' ? safeStorage.getSelectedStorageBackend() : 'basic_text');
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
