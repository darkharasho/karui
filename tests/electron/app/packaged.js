// karui-only: a packaged KarUI app (resources/app beside the renamed host); electron-ref only
// host-only: runs unpackaged `electron <dir>`. tests/packaged.rs of karui-host runs this.
const path = require('node:path');
const { app } = require('electron');

// The install folder, two above `resources/app`.
const dir = path.resolve(app.getAppPath(), '../..');
const short = (value) =>
  value === process.execPath ? '<exe>' : value.replace(dir, '<dir>').split(path.sep).join('/');

console.log('isPackaged', app.isPackaged);
console.log('defaultApp', process.defaultApp, 'defaultApp' in process);
console.log('resourcesPath', short(process.resourcesPath));
console.log('appPath', short(app.getAppPath()));
console.log('argv', JSON.stringify(process.argv.map(short)));
console.log('userData', path.basename(app.getPath('userData')));
console.log('launcher variable', process.env.KARUI_LAUNCHER);
console.error(`execPath=${process.execPath}`);
// Linux only: elsewhere this would register the scheme for the real user.
if (process.platform === 'linux') {
  console.log('registered', app.setAsDefaultProtocolClient('karui-test'));
  console.log('is default', app.isDefaultProtocolClient('karui-test'));
  // A path the app passes is stored as it is.
  app.setAsDefaultProtocolClient('karui-explicit', process.execPath);
}
app.exit(0);
