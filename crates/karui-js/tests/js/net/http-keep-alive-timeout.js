// An unref'd server keeps the process alive through an idle keep-alive connection until
// keepAliveTimeout + keepAliveTimeoutBuffer (default 5000 + 1000 ms) pass; then the server
// closes it and the process exits. 0 disables the limit (not run here: it never exits).
'use strict';
const http = require('http');
const net = require('net');

const server = http.createServer((req, res) => res.end(`hi ${req.url}`));
console.log('defaults', server.keepAliveTimeout, server.keepAliveTimeoutBuffer);
server.keepAliveTimeout = 300;
server.keepAliveTimeoutBuffer = 0;
let answeredAt = 0;
server.listen(0, '127.0.0.1', () => {
  server.unref();
  const socket = net.connect(server.address().port, '127.0.0.1');
  socket.setEncoding('utf8');
  let data = '';
  socket.on('data', (chunk) => {
    data += chunk;
    if (!data.endsWith('hi /a')) return;
    console.log(data.split('\r\n')[0]);
    answeredAt = Date.now();
    // Only the server's side of the connection keeps the process alive now.
    socket.unref();
  });
  socket.write('GET /a HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n');
});
process.on('exit', (code) => {
  const elapsed = Date.now() - answeredAt;
  console.log('exit', code, elapsed >= 250 && elapsed < 2500 ? 'in time' : `after ${elapsed} ms`);
});
