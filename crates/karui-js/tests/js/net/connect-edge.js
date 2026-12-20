'use strict';
// A write queued while connecting fails with ERR_SOCKET_CLOSED_BEFORE_CONNECTION if the socket is
// destroyed first, and options.path must be a string. (Node's
// test-net-write-cb-on-destroy-before-connect.js and test-net-better-error-messages-path.js.)
const net = require('net');

try {
  net.createConnection({ path: {} });
} catch (e) {
  console.log('path {}', e.code);
}

const server = net.createServer();
server.listen(0, () => {
  const socket = new net.Socket();
  socket.on('connect', () => console.log('connected?'));
  socket.connect({ port: server.address().port });
  console.log('connecting', socket.connecting);
  socket.write('foo', (err) => console.log('write callback', err.name, err.code, err.message));
  socket.on('close', () => console.log('close'));
  socket.destroy();
  server.close();
});
