'use strict';
// A client socket paused before it connects doesn't start reading, so (as a libuv handle that
// isn't reading) it doesn't keep the process alive. (Node's test-net-connect-paused-connection.js.)
const net = require('net');

net.createServer((conn) => conn.unref()).listen(0, function() {
  const socket = net.connect(this.address().port, 'localhost').pause();
  socket.on('connect', () => console.log('connected, paused:', socket.isPaused()));
  setTimeout(() => console.log('still alive'), 1000).unref();
}).unref();
process.on('exit', () => console.log('exit'));
