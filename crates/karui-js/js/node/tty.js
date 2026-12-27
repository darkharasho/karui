'use strict';

// node:tty: only `isatty`, for the standard streams.

const { tty } = internal.ops.processInfo();

function isatty(fd) {
  return tty[fd] === true && typeof fd === 'number';
}

module.exports = { isatty };
