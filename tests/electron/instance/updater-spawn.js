// karui-only: only electron-updater's start of a new AppImage goes through the shell that waits
// linux-only: that is the only place it does
const { spawn } = require('node:child_process');

const program = '/nonexistent/$(echo x) "new\'.AppImage';
const start = (label, env, args = ['--flag', 'a b']) => {
  const child = spawn(program, args, { env, stdio: 'ignore', detached: true });
  child.on('error', () => {});
  child.on('exit', () => {});
  const shell = child.spawnfile === '/bin/sh';
  console.log(label, shell, JSON.stringify(shell ? child.spawnargs.slice(-1 - args.length) : child.spawnargs));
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
setImmediate(() => require('electron').app.exit(0));
