'use strict';
// electron-updater starts the new AppImage and only then quits the app. An Electron app would use
// the data folder at once, while this process still does, so a shell waits for this process to end
// (30 s at most) and then becomes the new app. Every other `spawn` is left alone.

const childProcess = require('internal/loader').requireBuiltin('child_process');

// $1 is this process, the rest the new app and its arguments. A plain `sleep` may take only whole
// seconds.
const WAIT_THEN_START = `pid=$1; shift; n=0
while [ $n -lt 300 ] && kill -0 "$pid" 2>/dev/null; do sleep 0.1 || sleep 1; n=$((n + 1)); done
exec "$@"`;

const { spawn } = childProcess;
childProcess.spawn = function (file, args, options) {
  const list = Array.isArray(args) ? args : [];
  const settings = Array.isArray(args) ? options : (options ?? args);
  const env = settings?.env;
  if (env?.APPIMAGE_SILENT_INSTALL !== 'true' || env.APPIMAGE_EXIT_AFTER_INSTALL) return spawn(file, args, options);
  return spawn('/bin/sh', ['-c', WAIT_THEN_START, 'sh', String(process.pid), file, ...list], settings);
};
