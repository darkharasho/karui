// A TCP server on port 0 echoes `pong:<data>` to a client, which then closes; the server closes
// after its connection does, and the process exits.
'use strict';
const net = require('net');

const server = net.createServer((conn) => {
  conn.setEncoding('utf8');
  conn.on('data', (data) => {
    console.log('server: data', data, conn.remoteAddress, conn.remotePort > 0);
    conn.end(`pong:${data}`);
  });
});
console.log('listening before listen', server.listening, server.address());
server.on('listening', () => console.log('server: listening event', server.listening));
server.listen(0, '127.0.0.1', () => {
  const address = server.address();
  console.log('server: address', address.address, address.family, address.port > 0);
  const client = net.connect(address.port, '127.0.0.1');
  console.log('client: connecting', client.connecting, client instanceof net.Socket);
  client.setEncoding('utf8');
  client.on('connect', () => {
    console.log('client: connect', client.remoteAddress, client.remotePort === address.port);
    client.write('ping');
  });
  let reply = '';
  client.on('data', (data) => (reply += data));
  client.on('end', () => console.log('client: end', reply));
  client.on('close', (hadError) => {
    console.log('client: close', hadError);
    server.close(() => console.log('server: closed', server.listening));
  });
});
process.on('exit', (code) => console.log('exit', code));
