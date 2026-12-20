// After a request and server.close(), the port is free again: a new server listens on it, as
// HML's OAuth callback does on a second sign-in.
'use strict';
const http = require('http');

const handler = (req, res) => res.end('ok');
const first = http.createServer(handler);
first.listen(0, '127.0.0.1', async () => {
  const { port } = first.address();
  const res = await fetch(`http://127.0.0.1:${port}/`);
  console.log('first', res.status, await res.text());
  first.close(() => {
    console.log('first closed');
    const second = http.createServer(handler);
    second.on('error', (err) => console.log('relisten error', err.code));
    second.listen(port, '127.0.0.1', async () => {
      console.log('relisten ok', second.address().port === port);
      const again = await fetch(`http://127.0.0.1:${port}/`);
      console.log('second', again.status, await again.text());
      second.close(() => console.log('second closed'));
    });
  });
});
process.on('exit', (code) => console.log('exit', code));
