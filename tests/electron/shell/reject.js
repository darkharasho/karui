// rustron-only: Electron would open file: URLs; Rustron refuses non-web schemes, like HML's own allow-list
const { app, shell } = require('electron');

app.whenReady().then(async () => {
  for (const url of ['file:///etc/passwd', 'javascript:alert(1)', 'not a url']) {
    try {
      await shell.openExternal(url);
      console.log(url, 'opened');
    } catch (err) {
      console.log(url, 'rejected');
    }
  }
  app.exit(0);
});
