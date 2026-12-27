// The window title before a page loads, and for pages with a <title>, without one, with an empty
// one, that set or clear document.title, and when the app keeps its own title.
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { app, BrowserWindow } = require('electron');

const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const dataUrl = (html) => `data:text/html;charset=utf-8,${encodeURIComponent(html)}`;

app.whenReady().then(async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'karui-title-'));
  const file = path.join(dir, 'no title.html');
  fs.writeFileSync(file, '<p>none</p>');

  async function run(name, html, options = {}, prevent = false) {
    const win = new BrowserWindow({ show: false, width: 300, height: 200, ...options });
    const wc = win.webContents;
    // A data: page with no title of its own is called after its URL (Electron unescapes some of it).
    const shown = (title) => (title.startsWith('data:') ? '<url>' : JSON.stringify(title));
    const log = (what, ...rest) => console.log(`${name}: ${what}`, shown(win.getTitle()), shown(wc.getTitle()), ...rest);
    log('new', win.getTitle() === app.getName());
    win.on('page-title-updated', (event, title, explicitSet) => {
      log('window event', shown(title), explicitSet);
      if (prevent) event.preventDefault();
    });
    wc.on('page-title-updated', (event, title, explicitSet) => log('contents event', shown(title), explicitSet));
    wc.on('dom-ready', () => log('dom-ready'));
    await (html === null ? win.loadFile(file) : win.loadURL(dataUrl(html)));
    await wait(400);
    log('end');
    return win;
  }

  const static_ = await run('static', '<title> The \n page </title>');
  static_.setTitle('Set');
  console.log('setTitle:', static_.getTitle(), static_.webContents.getTitle());
  await static_.loadFile(file);
  await wait(100);
  console.log('then a page without a title:', static_.getTitle(), static_.webContents.getTitle());

  await run('option', '<title>Page</title>', { title: 'Option' });
  await run('empty option', '<title>Page</title>', { title: '' });
  await run('prevented', '<title>Page</title>', { title: 'Option' }, true);
  await run('no title', null);
  await run('no title, option', null, { title: 'Option' });
  await run('no title, data', '<p>none</p>');
  await run('empty title', '<title> </title>');
  await run('script', '<title>Static</title><script>document.title = "Script"</script>');
  await run('same again', '<title>Page</title><script>setTimeout(() => { document.title = "Page" }, 100)</script>');
  await run('cleared', '<title>Page</title><script>setTimeout(() => { document.title = "" }, 100)</script>');
  fs.rmSync(dir, { recursive: true });
  app.exit(0);
});
