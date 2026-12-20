// rustron-only: Windows registers the scheme in HKCU; elsewhere the checks are skipped
const { app } = require('electron');

const scheme = 'rustron-test-scheme';
app.whenReady().then(() => {
  if (process.platform === 'win32') {
    const check = (label, ok) => {
      if (!ok) throw new Error(`protocol client check failed: ${label}`);
    };
    check('not registered first', !app.isDefaultProtocolClient(scheme));
    check('registered', app.setAsDefaultProtocolClient(scheme));
    check('is default', app.isDefaultProtocolClient(scheme));
    check('removed', app.removeAsDefaultProtocolClient(scheme));
    check('not default after', !app.isDefaultProtocolClient(scheme));
  } else if (app.setAsDefaultProtocolClient(scheme)) {
    throw new Error('setAsDefaultProtocolClient should return false off Windows');
  }
  console.log('done');
  app.exit(0);
});
