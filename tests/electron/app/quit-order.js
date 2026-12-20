const { app } = require('electron');
process.on('exit', (code) => console.log('process exit', code));
app.on('before-quit', () => console.log('before-quit'));
app.on('will-quit', () => console.log('will-quit'));
app.on('quit', (event, code) => console.log('quit', code));
app.whenReady().then(() => {
  console.log('ready', app.isReady());
  app.quit();
});
