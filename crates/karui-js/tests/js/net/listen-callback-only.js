'use strict';
// server.listen(callback) listens on a random port, as server.listen() does.
// (Node's test-net-end-destroyed.js, test-net-remote-address.js and others.)
const net = require('net');
const http = require('http');

const server = net.createServer();
server.listen(() => {
  console.log('net', server.address().port > 0);
  server.close(() => {
    const httpServer = http.createServer();
    httpServer.listen(() => {
      console.log('http', httpServer.address().port > 0);
      httpServer.close();
    });
  });
});
