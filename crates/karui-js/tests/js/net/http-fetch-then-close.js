// fetch() to the process's own server, then server.close(): the idle keep-alive connection ends
// with it, 'close' is emitted and the process exits well before the 6 s keep-alive timeout.
'use strict';
const http = require('http');

const started = Date.now();
const server = http.createServer((req, res) => res.end(`hi ${req.url}`));
server.listen(0, '127.0.0.1', async () => {
  const res = await fetch(`http://127.0.0.1:${server.address().port}/a`);
  console.log(res.status, await res.text());
  server.close(() => console.log('closed'));
});
process.on('exit', (code) => {
  const elapsed = Date.now() - started;
  console.log('exit', code, elapsed < 5000 ? 'in time' : `after ${elapsed} ms`);
});
