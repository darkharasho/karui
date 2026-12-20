// rustron-only
// Fetched bodies that are never read are freed once garbage-collected: their connections close.
// The work runs in a child with the test hook `gc()` (RUSTRON_EXPOSE_GC=1, Node's --expose-gc).
'use strict';

const { spawnSync } = require('child_process');
const path = require('path');

const child = spawnSync(process.execPath, [path.join(__dirname, '_unread-body-child.js')], {
  env: { ...process.env, RUSTRON_EXPOSE_GC: '1' },
  encoding: 'utf8',
});
process.stdout.write(child.stdout);
process.stderr.write(child.stderr);
console.log('child exit', child.status);
