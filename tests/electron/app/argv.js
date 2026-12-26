// app-dir: fixture-argv
// args: nxm://test/1 plain
// `electron <app-dir> a b` gives argv [electron, <app-dir>, a, b], and `second-instance` gets the
// second process's argv in the same layout.
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { spawn } = require('node:child_process');
const { app } = require('electron');

// Switches are left out: the reference run adds --no-sandbox, and Chromium adds its own.
const layout = (argv) =>
  JSON.stringify(
    argv
      .filter((a) => !a.startsWith('--'))
      .map((a) => (a === process.execPath ? '<exe>' : a === app.getAppPath() ? '<app>' : a)),
  );

const childDir = process.env.KARUI_ARGV_TEST_DIR;
const dir = childDir ?? fs.mkdtempSync(path.join(os.tmpdir(), 'karui-argv-'));
app.setPath('userData', dir);

if (childDir) {
  app.requestSingleInstanceLock();
  console.log('child argv:', layout(process.argv));
  app.exit(0);
} else {
  console.log('argv:', layout(process.argv));
  app.requestSingleInstanceLock();
  let second = null;
  app.on('second-instance', (event, argv) => {
    second = layout(argv);
  });
  app.whenReady().then(() => {
    const flags = process.versions.chrome ? ['--no-sandbox'] : [];
    const child = spawn(process.execPath, [...flags, app.getAppPath(), 'nxm://test/2', 'second'], {
      env: { ...process.env, KARUI_ARGV_TEST_DIR: dir },
    });
    let output = '';
    child.stdout.on('data', (chunk) => {
      output += chunk;
    });
    child.on('close', () => {
      process.stdout.write(output);
      console.log('second-instance argv:', second);
      app.releaseSingleInstanceLock();
      fs.rmSync(dir, { recursive: true, force: true });
      app.exit(0);
    });
  });
}
