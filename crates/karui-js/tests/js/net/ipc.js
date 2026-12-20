// The exchange of HML's cli/transport.ts over a local socket: a Unix socket on POSIX, a named
// pipe on Windows. One JSON request line, one JSON reply, then the server closes.
'use strict';
const fs = require('fs');
const net = require('net');
const os = require('os');
const path = require('path');

const windows = process.platform === 'win32';
const socketPath = windows
  ? `\\\\.\\pipe\\rustron-test-${process.pid}`
  : path.join(os.tmpdir(), `rustron-test-${process.pid}.sock`);
if (!windows) fs.rmSync(socketPath, { force: true });

const server = net.createServer((conn) => {
  let buf = '';
  conn.setEncoding('utf8');
  conn.on('error', () => undefined);
  conn.on('data', (chunk) => {
    buf += chunk;
    const nl = buf.indexOf('\n');
    if (nl === -1) return;
    conn.pause();
    const req = JSON.parse(buf.slice(0, nl));
    console.log('server: request', JSON.stringify(req), conn.remoteAddress);
    conn.end(JSON.stringify({ code: 0, stdout: req.argv.join(' ') }) + '\n');
  });
});

server.listen(socketPath, () => {
  console.log('server: address is the path', server.address() === socketPath);
  const conn = net.createConnection(socketPath);
  let buf = '';
  conn.setEncoding('utf8');
  conn.on('connect', () => {
    console.log('client: connect');
    conn.write(JSON.stringify({ token: 't', argv: ['list', 'mods'], cwd: '.' }) + '\n');
  });
  conn.on('data', (chunk) => (buf += chunk));
  conn.on('error', (e) => console.log('client: error', e.code));
  conn.on('end', () => {
    console.log('client: reply', JSON.stringify(JSON.parse(buf)));
    server.close(() => {
      console.log('server: closed');
      console.log('socket file gone', windows || !fs.existsSync(socketPath));
    });
  });
});
process.on('exit', (code) => console.log('exit', code));
