'use strict';

// A helper for the fs tests, not a test (js_suite skips files starting with `_`).
//
// makeTmp(name) makes a fresh directory under the temp dir and removes it when the process exits.

const fs = require('fs');
const os = require('os');
const path = require('path');

function makeTmp(name) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), `rustron-${name}-`));
  process.on('exit', () => fs.rmSync(dir, { recursive: true, force: true }));
  return dir;
}

// `text` with `dir` replaced by `<tmp>` and backslashes by slashes, for output that is the same
// everywhere.
function scrub(text, dir) {
  return String(text).split(dir).join('<tmp>').replace(/\\/g, '/');
}

module.exports = { makeTmp, scrub };
