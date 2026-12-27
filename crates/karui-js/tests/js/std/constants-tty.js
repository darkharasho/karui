'use strict';

// Two old modules electron-updater's dependencies load: `constants` (graceful-fs) and `tty` (debug).

const constants = require('constants');
const fs = require('fs');
const tty = require('tty');

console.log(require('node:constants') === constants, require('node:tty') === tty);
console.log(['O_RDONLY', 'O_WRONLY', 'O_CREAT', 'S_IFMT', 'X_OK'].every((name) => constants[name] === fs.constants[name]));
console.log(constants.SIGTERM, constants.hasOwnProperty('SIGKILL'), constants.hasOwnProperty('O_NOTHING'));

// The test's stdout and stderr are pipes.
console.log(tty.isatty(1), tty.isatty(2), tty.isatty(12345), tty.isatty(-1), tty.isatty('1'), tty.isatty());
