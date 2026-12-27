// The app updater-smoke.mjs updates: checks for updates with the real electron-updater and prints
// what happens, one JSON object a line. It never installs anything.
const { existsSync, readdirSync } = require('node:fs');
const { app } = require('electron');
const { autoUpdater } = require('electron-updater');

const say = (event, details = {}) => console.log(JSON.stringify({ event, ...details }));
const checks = Number(process.env.UPDATE_FIXTURE_CHECKS ?? 1);

autoUpdater.autoInstallOnAppQuit = false;
autoUpdater.logger = Object.fromEntries(['info', 'warn', 'error'].map((level) => [level, (text) => console.error(level, text)]));
autoUpdater.on('update-available', ({ version }) => say('update-available', { version }));
autoUpdater.on('update-not-available', ({ version }) => say('update-not-available', { version }));
autoUpdater.on('download-progress', ({ percent, transferred, total }) => say('download-progress', { percent, transferred, total }));
autoUpdater.on('update-downloaded', ({ version, downloadedFile }) => say('update-downloaded', { version, downloadedFile }));
autoUpdater.on('error', ({ message, code }) => say('error', { message, code }));

app.whenReady().then(async () => {
  for (let i = 0; i < checks; i++) {
    // Rejections were already reported by 'error'.
    const result = await autoUpdater.checkForUpdates().catch(() => null);
    await result?.downloadPromise?.catch(() => null);
    const folder = autoUpdater.downloadedUpdateHelper?.cacheDirForPendingUpdate;
    say('checked', { active: result !== null, pending: existsSync(folder) ? readdirSync(folder) : [] });
  }
  app.exit(0);
});
