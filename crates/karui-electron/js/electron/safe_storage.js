'use strict';
// `safeStorage`: values encrypted with a key from the system's store, in Chromium's format. The
// ops find the key on first use.

const { ops } = internal;
const { app } = require('electron/app');

const ENCRYPT = 'Error while encrypting the text provided to safeStorage.encryptString.';
const DECRYPT = 'Error while decrypting the ciphertext provided to safeStorage.decryptString.';

// What the key is looked up by.
const owner = () => [app.getName(), app.getPath('userData')];

function requireReady() {
  if (!app.isReady()) throw new Error('safeStorage cannot be used before app is ready');
}

const safeStorage = {
  isEncryptionAvailable: () => app.isReady() && ops.safeStorageStatus(...owner()).available,
  getSelectedStorageBackend: () => (app.isReady() ? ops.safeStorageStatus(...owner()).backend : 'unknown'),
  encryptString(plainText) {
    requireReady();
    if (typeof plainText !== 'string') {
      throw new TypeError('Error processing argument at index 0, conversion failure from ');
    }
    try {
      return Buffer.from(ops.safeStorageEncrypt(plainText, ...owner()));
    } catch {
      throw new Error(`${ENCRYPT} Encryption is not available.`);
    }
  },
  decryptString(encrypted) {
    requireReady();
    if (!(encrypted instanceof Uint8Array)) {
      throw new Error('Expected the first argument of decryptString() to be a buffer');
    }
    try {
      return ops.safeStorageDecrypt(encrypted, ...owner());
    } catch (err) {
      if (err.code === 'ERR_KARUI_NO_KEY') {
        throw new Error('Error while decrypting the text provided to safeStorage.decryptString. Decryption is not available.');
      }
      const prefix = Buffer.from(encrypted.subarray(0, 3)).toString('latin1');
      if (prefix === 'v10' || prefix === 'v11') throw new Error(DECRYPT);
      throw new Error(`${DECRYPT} Ciphertext does not appear to be encrypted.`);
    }
  },
};

module.exports = { safeStorage };
