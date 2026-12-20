// exit: 4
const { app } = require('electron');
app.on('before-quit', () => console.log('before-quit'));
app.on('will-quit', () => console.log('will-quit'));
app.whenReady().then(() => {
  console.log('exiting');
  app.exit(4);
});
