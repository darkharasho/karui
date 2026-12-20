// rustron-only
// stderr-contains: UnhandledPromiseRejectionWarning
// An unhandled rejection in the main process does not end the app (Electron shows an error box
// and goes on). The box blocks under a real Electron, so the case replaces it.
try {
  require('electron').dialog.showErrorBox = () => {};
} catch {}
setTimeout(() => {
  Promise.reject(new Error('boom'));
}, 10);
setTimeout(() => console.log('still running'), 50);
setTimeout(() => {
  console.log('exiting');
  process.exit(0);
}, 100);
