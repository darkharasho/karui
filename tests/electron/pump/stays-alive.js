// exit: 3
// Electron keeps the main process alive until quit, even with nothing else to wait for.
const { app } = require('electron');
app.whenReady().then(() => {
  setTimeout(() => app.exit(3), 100);
});
