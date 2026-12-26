// karui-only: Windows registers the scheme in HKCU; elsewhere protocol-client-linux.js covers it
const { execFileSync } = require('node:child_process');
const { app } = require('electron');

// This run's own key, so a leftover can't fail a later one.
const scheme = `karui-test-scheme-${process.pid}`;
app.whenReady().then(() => {
  // Nothing is registered off Windows here: this case has no temp XDG dirs.
  if (process.platform === 'win32') {
    const check = (label, ok) => {
      if (!ok) throw new Error(`protocol client check failed: ${label}`);
    };
    check('not registered first', !app.isDefaultProtocolClient(scheme));
    try {
      check('registered', app.setAsDefaultProtocolClient(scheme));
      check('is default', app.isDefaultProtocolClient(scheme));
      const command = execFileSync('reg', ['query', `HKCU\\Software\\Classes\\${scheme}\\shell\\open\\command`, '/ve'], {
        encoding: 'utf8',
      });
      check(`command has --app-dir: ${command}`, command.includes(` --app-dir "${app.getAppPath()}" "%1"`));
      check('removed', app.removeAsDefaultProtocolClient(scheme));
      check('not default after', !app.isDefaultProtocolClient(scheme));
    } finally {
      app.removeAsDefaultProtocolClient(scheme);
    }
  }
  console.log('done');
  app.exit(0);
});
