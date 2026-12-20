// Two keep-alive connections are idle after a response each; one client disconnects, then
// server.close() ends the other one, emits 'close', and the process exits.
'use strict';
const http = require('http');
const net = require('net');

let bEnded = false;
const server = http.createServer((req, res) => res.end(`hi ${req.url}`));

function client(port, path) {
  return new Promise((resolve) => {
    const socket = net.connect(port, '127.0.0.1');
    let data = '';
    socket.setEncoding('utf8');
    socket.on('data', (chunk) => {
      data += chunk;
      if (data.endsWith(`hi ${path}`)) resolve({ socket, status: data.split('\r\n')[0] });
    });
    socket.write(`GET ${path} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n`);
  });
}

server.listen(0, '127.0.0.1', async () => {
  const { port } = server.address();
  const a = await client(port, '/a');
  const b = await client(port, '/b');
  console.log('a', a.status);
  console.log('b', b.status);
  b.socket.on('end', () => (bEnded = true));
  a.socket.on('close', () => {
    setTimeout(() => {
      console.log('closing');
      server.close(() => console.log('closed'));
    }, 50);
  });
  a.socket.destroy();
});
process.on('exit', (code) => console.log('exit', code, 'b ended', bEnded));
