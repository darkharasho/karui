const { app } = require('electron');
let first = true;
app.on('before-quit', (event) => {
  console.log('before-quit', first ? 'prevented' : 'allowed');
  if (first) {
    first = false;
    event.preventDefault();
    setTimeout(() => app.quit(), 20);
  }
});
app.on('will-quit', () => console.log('will-quit'));
app.on('quit', () => console.log('quit'));
app.whenReady().then(() => app.quit());
