'use strict';
// `shell`: hands links and paths to the desktop. Only web and mail links open (the allow-list apps
// like HML already apply to their own links).

const { ops } = internal;

const ALLOWED = new Set(['http:', 'https:', 'mailto:']);

const shell = {
  async openExternal(url) {
    let parsed;
    try {
      parsed = new URL(String(url));
    } catch {
      throw new Error('Failed to open URL: ' + String(url));
    }
    if (!ALLOWED.has(parsed.protocol)) {
      throw new Error(`Rustron only opens http, https and mailto links (not ${parsed.protocol})`);
    }
    const error = ops.shellOpen(parsed.href);
    if (error) throw new Error(`Failed to open URL: ${error}`);
  },

  // Resolves to '' on success, or the error text, as Electron.
  async openPath(path) {
    return ops.shellOpen(String(path));
  },

  showItemInFolder(path) {
    ops.shellShow(String(path));
  },

  beep() {},
};

module.exports = { shell };
