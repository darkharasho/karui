// A listening server keeps the process alive on its own: the only timer is unref'd. An unref'd
// server does not. The timer connects, gets a reply and closes the server; then the process
// exits.
'use strict';
const net = require('net');

const idle = net.createServer();
idle.listen(0, '127.0.0.1');
console.log('unref returns the server', idle.unref() === idle);

const server = net.createServer((conn) => conn.end('reply'));
server.listen(0, () => {
  setTimeout(() => {
    const conn = net.connect(server.address().port, '127.0.0.1');
    conn.setEncoding('utf8');
    conn.on('data', (data) => console.log(data));
    conn.on('end', () => server.close(() => console.log('closed')));
  }, 50).unref();
});
process.on('exit', (code) => console.log('exit', code, idle.listening));
