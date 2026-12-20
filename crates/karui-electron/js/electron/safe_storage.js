'use strict';
// `safeStorage`: reports unavailable (D10); the Chromium-compatible format is M5.

const safeStorage = {
  isEncryptionAvailable: () => false,
  getSelectedStorageBackend: () => (process.platform === 'linux' ? 'basic_text' : 'unknown'),
  encryptString() {
    throw new Error('Error while encrypting the text provided to safeStorage.encryptString. Encryption is not available.');
  },
  decryptString() {
    throw new Error('Error while decrypting the text provided to safeStorage.decryptString. Decryption is not available.');
  },
};

module.exports = { safeStorage };
