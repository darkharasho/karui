const { app, BrowserWindow } = require('electron');

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
app.whenReady().then(async () => {
  const win = new BrowserWindow({ show: true, width: 300, height: 200 });
  for (const e of ['maximize', 'unmaximize', 'enter-full-screen', 'leave-full-screen', 'minimize', 'restore']) {
    win.on(e, () => console.log('event', e));
  }
  await win.loadURL('data:text/html,<p>state');
  await sleep(300);
  const steps = [
    ['maximize', () => win.maximize(), () => win.isMaximized()],
    ['unmaximize', () => win.unmaximize(), () => win.isMaximized()],
    ['setFullScreen(true)', () => win.setFullScreen(true), () => win.isFullScreen()],
    ['setFullScreen(false)', () => win.setFullScreen(false), () => win.isFullScreen()],
    ['minimize', () => win.minimize(), () => win.isMinimized()],
    ['restore', () => win.restore(), () => win.isMinimized()],
  ];
  for (const [label, run, get] of steps) {
    run();
    await sleep(600);
    console.log(label, '->', get());
  }
  app.exit(0);
});
