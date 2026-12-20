'use strict';
// Closing a server from a 'beforeExit' listener is more loop work, as a libuv handle close is,
// so 'beforeExit' comes again. (Node's test-process-beforeexit.js.)
const net = require('net');

let n = 0;
process.on('beforeExit', () => {
  console.log('beforeExit', ++n);
  if (n === 1) {
    net.createServer().listen(0).on('listening', function() {
      this.close(() => console.log('closed'));
    });
  }
  if (n === 2) setTimeout(() => console.log('timer'), 1);
});
process.on('exit', () => console.log('exit'));
