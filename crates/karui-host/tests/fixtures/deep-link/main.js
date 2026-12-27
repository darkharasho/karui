// The app of tests/deep_link.rs. The first instance registers KARUI_DEEP_LINK_SCHEME, then waits
// for the second one and writes the link it was started with to KARUI_DEEP_LINK_OUT.
const fs = require('node:fs');
const path = require('node:path');
const { app } = require('electron');

const scheme = process.env.KARUI_DEEP_LINK_SCHEME;
const out = process.env.KARUI_DEEP_LINK_OUT;

if (!app.requestSingleInstanceLock()) {
  app.quit();
} else {
  app.on('second-instance', (event, argv) => {
    const url = argv.find((a) => a.startsWith(`${scheme}://`));
    fs.writeFileSync(path.join(out, 'got.txt'), url ?? `no link in ${JSON.stringify(argv)}`);
    app.quit();
  });
  app.whenReady().then(() => {
    const ok = app.setAsDefaultProtocolClient(scheme) && app.isDefaultProtocolClient(scheme);
    fs.writeFileSync(path.join(out, 'ready.txt'), String(ok));
  });
}
