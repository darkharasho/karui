// The flow of HML's Nexus OAuth callback: an http server on port 0 answers a fetch to
// /cb?code=x with an HTML page; then the server closes and the process exits.
'use strict';
const http = require('http');

let port;
const server = http.createServer((req, res) => {
  const url = new URL(req.url, 'http://127.0.0.1');
  console.log('server:', req.method, req.url, url.pathname, url.searchParams.get('code'));
  console.log('server: headers', req.headers.host === `127.0.0.1:${port}`, typeof req.headers.accept);
  console.log('server: request is readable', req instanceof require('stream').Readable);
  if (url.pathname !== '/cb') {
    res.statusCode = 404;
    console.log('server: before write', res.headersSent);
    res.write('not ');
    res.end('found');
    return;
  }
  res.setHeader('X-Test', 'yes');
  const same = res.writeHead(200, { 'Content-Type': 'text/html; charset=utf-8' });
  same.end('<!doctype html><p>Signed in. You can close this tab.</p>');
  console.log('server: headersSent', res.headersSent, same === res, res.statusCode);
});

server.listen(0, '127.0.0.1', async () => {
  port = server.address().port;
  console.log('listening', server.address().address, server.address().family);
  const ok = await fetch(`http://127.0.0.1:${port}/cb?code=x`);
  console.log('client:', ok.status, ok.headers.get('content-type'), ok.headers.get('x-test'));
  console.log('client: body', await ok.text());
  const missing = await fetch(`http://127.0.0.1:${port}/other`);
  console.log('client:', missing.status, await missing.text());
  server.close(() => console.log('server: closed'));
});
process.on('exit', (code) => console.log('exit', code));
