const { app } = require('electron');
app.whenReady().then(() => {
  console.log('ready');
  app.exit(0);
});
