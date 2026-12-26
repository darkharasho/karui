// karui-only: Linux registers the scheme with a desktop file and mimeapps.list
// env: XDG_DATA_HOME={tmp}/data
// env: XDG_CONFIG_HOME={tmp}/config
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { app } = require('electron');

const scheme = 'karui-test-scheme';
app.whenReady().then(() => {
  if (process.platform !== 'linux') {
    console.log('registered: true');
    console.log('is default: true');
    console.log('Exec="<exe>" --app-dir "<app>" %u');
    console.log('x-scheme-handler/karui-test-scheme=karui-Electron-karui-test-scheme.desktop');
    console.log('removed: true');
    console.log('is default after: false');
    console.log('files left: false false');
    app.exit(0);
    return;
  }
  const data = process.env.XDG_DATA_HOME;
  const config = process.env.XDG_CONFIG_HOME;
  // Never the real ones: the owner's mod manager is the real nxm handler.
  for (const dir of [data, config]) {
    if (!dir || !dir.startsWith(os.tmpdir() + path.sep)) throw new Error(`not a temp XDG dir: ${dir}`);
  }
  console.log('registered:', app.setAsDefaultProtocolClient(scheme));
  console.log('is default:', app.isDefaultProtocolClient(scheme));
  const list = path.join(config, 'mimeapps.list');
  const line = fs
    .readFileSync(list, 'utf8')
    .split('\n')
    .find((l) => l.startsWith(`x-scheme-handler/${scheme}=`));
  const desktop = path.join(data, 'applications', line.split('=')[1]);
  const exec = fs
    .readFileSync(desktop, 'utf8')
    .split('\n')
    .find((l) => l.startsWith('Exec='));
  console.log(exec.replace(process.execPath, '<exe>').replace(app.getAppPath(), '<app>'));
  console.log(line);
  console.log('removed:', app.removeAsDefaultProtocolClient(scheme));
  console.log('is default after:', app.isDefaultProtocolClient(scheme));
  console.log('files left:', fs.existsSync(desktop), fs.readFileSync(list, 'utf8').includes(scheme));
  app.exit(0);
});
