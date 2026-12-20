// rustron-only: D10, safeStorage reports unavailable until M5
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
