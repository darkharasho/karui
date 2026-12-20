// rustron-only
// stderr-contains: A JavaScript error occurred in the main process
// An uncaught exception in the main process does not end the app (Electron shows an error box
// and goes on). The box blocks under a real Electron, so the case replaces it.
try {
  require('electron').dialog.showErrorBox = () => {};
} catch {}
setTimeout(() => {
  throw new Error('boom');
}, 10);
setTimeout(() => console.log('still running'), 50);
setTimeout(() => {
  console.log('exiting');
  process.exit(0);
}, 100);
