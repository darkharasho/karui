'use strict';
// A closed socket can connect again, as in Node. (Node's test-net-reconnect.js.)
const net = require('net');

const server = net.createServer((socket) => {
  socket.end(`hello ${server.count = (server.count || 0) + 1}`);
});
server.listen(0, () => {
  const client = net.createConnection(server.address().port);
  client.setEncoding('utf8');
  let rounds = 0;
  client.on('data', (chunk) => console.log('data', chunk));
  client.on('end', () => console.log('end'));
  client.on('close', (hadError) => {
    console.log('close', hadError, client.destroyed);
    if (++rounds < 3) {
      client.connect(server.address().port, () => console.log('connected again', client.destroyed));
    } else {
      server.close();
    }
  });
});
