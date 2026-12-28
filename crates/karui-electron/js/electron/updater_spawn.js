'use strict';
// electron-updater starts the new AppImage and only then quits the app. An Electron app would use
// the data folder at once, while this process still does, so a shell waits for this process to end
// and then becomes the new app. If it doesn't end in time, the new app is not started: Electron
// can't wait by itself. Every other `spawn` is left alone, and so is one of a file that can't be
// run: electron-updater must get its `error`.

const childProcess = require('internal/loader').requireBuiltin('child_process');

const { accessSync, constants } = require('internal/loader').requireBuiltin('fs');

const canRun = (file) => {
  try {
    accessSync(file, constants.X_OK);
    return true;
  } catch {
    return false;
  }
};

const limit = internal.ops.appInfo().updateWaitMs;

// $1 is this process, $2 the tenths of a second to wait, the rest the new app and its arguments.
// `kill -0` also finds a process that has ended but whose parent has not asked about it yet. A
// plain `sleep` may take only whole seconds. Exits with the code of an updated app that gave up
// waiting (EXIT_STILL_CLOSING in karui-host's handoff.rs).
const WAIT_THEN_START = `pid=$1; limit=$2; shift 2; n=0
while kill -0 "$pid" 2>/dev/null && ! grep -q '^State:.*[ZX] ' "/proc/$pid/status" 2>/dev/null; do
  if [ $n -ge "$limit" ]; then
    printf 'KarUI: the app is still running, so %s was not started\\n' "$1" >&2
    exit 4
  fi
  if sleep 0.1 2>/dev/null; then n=$((n + 1)); else sleep 1; n=$((n + 10)); fi
done
exec "$@"`;

const { spawn } = childProcess;
childProcess.spawn = function (file, args, options) {
  const list = Array.isArray(args) ? args : [];
  const settings = Array.isArray(args) ? options : (options ?? args);
  const env = settings?.env;
  if (env?.APPIMAGE_SILENT_INSTALL !== 'true' || env.APPIMAGE_EXIT_AFTER_INSTALL || !canRun(file)) return spawn(file, args, options);
  const waiting = ['-c', WAIT_THEN_START, 'sh', String(process.pid), String(Math.ceil(limit / 100)), file, ...list];
  return spawn('/bin/sh', waiting, settings);
};
