// Rustron's stand-in for Node's test/common/fixtures.js: `path()` only.
'use strict';

const path = require('path');
const common = require('./index.js');

const fixturesDir = path.join(__dirname, '..', 'fixtures');

function fixturesPath(...args) {
  return path.join(fixturesDir, ...args);
}

module.exports = common[Symbol.for('rustron.common.strict')]({ path: fixturesPath }, 'fixtures.');
