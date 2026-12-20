// An unref'd http server with one connection from another process: the open connection keeps
// the process alive, and when the client closes it (the server side ends in the background,
// not in an op) the process exits at once, without waiting for the client process to exit.
'use strict';
const http = require('http');
const path = require('path');
const { spawn } = require('child_process');

let requestAt = 0;
// Keeps the process alive until the request arrives.
const wait = setTimeout(() => console.log('no request'), 20000);
const server = http.createServer((req, res) => {
  requestAt = Date.now();
  console.log('request', req.url);
  res.end(`hi ${req.url}`);
  clearTimeout(wait);
  setTimeout(() => console.log('timer'), 50);
});
server.listen(0, '127.0.0.1', () => {
  server.unref();
  const child = spawn(
    process.execPath,
    [path.join(__dirname, '_hold-connection.js'), String(server.address().port)],
    { stdio: 'ignore' },
  );
  child.unref();
});
process.on('exit', (code) => {
  const elapsed = Date.now() - requestAt;
  console.log('exit', code, elapsed >= 250 && elapsed < 1500 ? 'in time' : `after ${elapsed} ms`);
});
