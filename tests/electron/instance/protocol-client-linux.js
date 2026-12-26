// karui-only: Linux registers the scheme with a desktop file and mimeapps.list
// linux-only: the XDG files it reads are Linux's
// env: XDG_DATA_HOME={tmp}/data
// env: XDG_CONFIG_HOME={tmp}/config
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { app } = require('electron');

const scheme = 'karui-test-scheme';
app.whenReady().then(() => {
  const data = process.env.XDG_DATA_HOME;
  const config = process.env.XDG_CONFIG_HOME;
  // Never the real ones: the owner's mod manager is the real nxm handler.
  // A relative path (from a relative TMPDIR) would send KarUI to the real directories instead.
  for (const dir of [data, config]) {
    if (!dir || !path.isAbsolute(dir) || !dir.startsWith(os.tmpdir() + path.sep)) {
      console.error(`not an absolute temp XDG dir: ${dir}`);
      app.exit(1);
      return;
    }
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
