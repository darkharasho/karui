// linux-only: the app under test reads /proc and starts /bin/sh
// `app.relaunch()`: the new process gets the same arguments and environment, or the ones given,
// and starts only once the old one is gone. The app is a child of this one (relaunch.child.js);
// a relaunched process has no stdout, so everybody writes to a file.
const { spawn } = require('node:child_process');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { app } = require('electron');

const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'karui-relaunch-'));
// Under Electron the child needs the same flag the runner passes.
const flags = process.versions.chrome ? ['--no-sandbox'] : [];

// Runs the child until `count` processes have written their last line, `end`.
async function run(mode, count) {
  const file = path.join(dir, mode);
  fs.writeFileSync(file, '');
  const env = { ...process.env, KARUI_RELAUNCH_FILE: file, KARUI_RELAUNCH_MODE: mode };
  const child = spawn(process.execPath, [...flags, path.join(__dirname, 'relaunch.child.js'), 'last argument'], { env, stdio: 'ignore' });
  const deadline = Date.now() + 10_000;
  let lines;
  do {
    await new Promise((resolve) => setTimeout(resolve, 50));
    lines = fs.readFileSync(file, 'utf8').split('\n');
  } while (lines.filter((line) => line === 'end').length < count && Date.now() < deadline);
  child.kill();
  console.log(`-- ${mode}\n${lines.filter((line) => line !== 'end').join('\n')}`);
}

app.whenReady().then(async () => {
  await run('default', 1);
  await run('options', 2);
  fs.rmSync(dir, { recursive: true });
  app.exit(0);
});
