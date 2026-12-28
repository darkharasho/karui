// karui-only: only electron-updater's start of a new AppImage goes through the shell that waits
// linux-only: that is the only place it does
const { spawn } = require('node:child_process');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');

const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'karui-updater-spawn-'));
const program = path.join(dir, '$(echo x) "new\'.AppImage');
fs.writeFileSync(program, '#!/bin/sh\n', { mode: 0o755 });
const start = (label, env, args = ['--flag', 'a b']) => {
  const child = spawn(program, args, { env, stdio: 'ignore', detached: true });
  child.on('error', () => {});
  child.on('exit', () => {});
  const shell = child.spawnfile === '/bin/sh';
  const list = shell ? child.spawnargs.slice(-1 - args.length) : child.spawnargs;
  console.log(label, shell, JSON.stringify(list).replaceAll(dir, '<dir>'));
  child.kill();
};
start('silent install:', { APPIMAGE_SILENT_INSTALL: 'true' });
start('no arguments:', { APPIMAGE_SILENT_INSTALL: 'true' }, []);
start('on quit:', { APPIMAGE_SILENT_INSTALL: 'true', APPIMAGE_EXIT_AFTER_INSTALL: 'true' });
start('another value:', { APPIMAGE_SILENT_INSTALL: '1' });
start('anything else:', {});
start('no environment:', undefined);
const script = spawn(program, { env: { APPIMAGE_SILENT_INSTALL: 'true' } });
script.on('error', () => {});
console.log('no list of arguments:', script.spawnfile);
script.kill();
// electron-updater learns from `error` that there is nothing to start.
const failed = (label, file) =>
  new Promise((resolve) => {
    const child = spawn(file, [], { env: { APPIMAGE_SILENT_INSTALL: 'true' }, stdio: 'ignore' });
    child.on('error', (err) => resolve(console.log(label, err.code)));
    child.on('exit', (code) => resolve(console.log(label, 'exit', code)));
  });
(async () => {
  await failed('a missing file:', path.join(dir, 'missing'));
  fs.writeFileSync(path.join(dir, 'plain'), '#!/bin/sh\n', { mode: 0o644 });
  await failed('a file that may not be run:', path.join(dir, 'plain'));
  fs.rmSync(dir, { recursive: true });
  require('electron').app.exit(0);
})();
