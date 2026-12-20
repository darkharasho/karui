'use strict';
// Writing to a socket the other side has ended (allowHalfOpen false) fails with EPIPE on the next
// tick. (Node's test-net-write-after-end-nt.js.)
const net = require('net');

const server = net.createServer((socket) => socket.end()).listen(0, () => {
  const client = net.connect(server.address().port, () => {
    let sync = true;
    client.on('error', (err) => {
      console.log('error event', err.code, sync);
      server.close();
    });
    client.on('end', () => {
      const ret = client.write('hello', (err) => console.log('callback', err.code, err.message, sync));
      console.log('write returned', ret);
      sync = false;
    });
    client.end();
  });
});
