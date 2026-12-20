// ChildProcess#spawn with no options.args must not crash with a TypeError. Output is normalized so it
// is identical on Linux (async ENOENT 'error' event) and Windows (libuv rejects an empty argv, so
// spawn throws EINVAL synchronously).
'use strict';
const { ChildProcess } = require('child_process');

function report(err) {
  if (err instanceof TypeError) return 'TypeError ' + err.message;
  return 'errno error ' + (typeof err.code === 'string') + ' ' + String(err.syscall).startsWith('spawn') +
    ' ' + (typeof err.errno === 'number');
}

const child = new ChildProcess();
child.on('error', (err) => {
  console.log('spawn failed:', report(err));
  console.log('spawnfile', child.spawnfile, 'spawnargs', JSON.stringify(child.spawnargs));
});
child.on('exit', () => {});
try {
  child.spawn({ file: 'rustron-no-such-command-for-spawn' });
} catch (err) {
  console.log('spawn failed:', report(err));
  console.log('spawnfile', child.spawnfile, 'spawnargs', JSON.stringify(child.spawnargs));
}
