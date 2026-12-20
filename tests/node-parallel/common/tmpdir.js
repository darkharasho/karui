// Rustron's stand-in for Node's test/common/tmpdir.js: `path` and `refresh()` only.
//
// The directory is tests/node-parallel/.tmp.<TEST_SERIAL_ID or 0>, as in Node, so run.mjs can give
// each parallel worker its own. refresh() empties it, and the process removes it on exit.
'use strict';

const fs = require('fs');
const path = require('path');
const common = require('./index.js');

const testRoot = path.resolve(__dirname, '..');
const tmpPath = path.join(testRoot, '.tmp.' + (process.env.TEST_SERIAL_ID || '0'));

function rm(pathname) {
  fs.rmSync(pathname, { maxRetries: 3, recursive: true, force: true });
}

let firstRefresh = true;
function refresh() {
  rm(tmpPath);
  fs.mkdirSync(tmpPath);

  if (firstRefresh) {
    firstRefresh = false;
    // Clean only when this process refreshed, so child processes can share the directory.
    process.on('exit', () => {
      // Leave the directory first, to avoid EBUSY on Windows.
      process.chdir(testRoot);
      try {
        rm(tmpPath);
      } catch (e) {
        console.error("Can't clean tmpdir:", tmpPath);
        throw e;
      }
    });
  }
}

module.exports = common[Symbol.for('rustron.common.strict')]({ path: tmpPath, refresh }, 'tmpdir.');
