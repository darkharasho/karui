// Helper for http-unref-conn-ends.js: sends one request to port argv[2], holds the connection
// 300 ms after the response, closes it, then stays alive another 1.5 s.
'use strict';
const net = require('net');
const socket = net.connect(Number(process.argv[2]), '127.0.0.1');
let data = '';
socket.setEncoding('utf8');
socket.on('data', (chunk) => {
  data += chunk;
  if (!data.endsWith('hi /x')) return;
  setTimeout(() => socket.destroy(), 300);
});
socket.write('GET /x HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n');
setTimeout(() => {}, 1800);
