'use strict';

// structuredClone(value, { transfer }) on SpiderMonkey's structured clone (src/engine/clone.rs).
// A value that cannot be cloned throws a DOMException named DataCloneError, as in Node.

const { ops } = internal;
const { coded } = require('internal/errors');
const { DOMException } = require('internal/web/dom_exception');

function structuredClone(value, options = undefined) {
  if (arguments.length === 0) throw coded(TypeError, 'ERR_MISSING_ARGS', 'The "value" argument must be specified');
  let transfer;
  if (options !== undefined && options !== null) {
    if (typeof options !== 'object') {
      throw coded(TypeError, 'ERR_INVALID_ARG_TYPE', 'The "options" argument must be of type object.');
    }
    if (options.transfer !== undefined) transfer = [...options.transfer];
  }
  try {
    return ops.structuredClone(value, transfer);
  } catch (err) {
    if (err !== null && typeof err === 'object' && typeof err.dataCloneError === 'string') {
      const what = typeof value === 'function' || typeof value === 'symbol' ? String(value) : 'The value';
      throw new DOMException(`${what} could not be cloned.`, 'DataCloneError');
    }
    throw err;
  }
}

module.exports = { structuredClone };
