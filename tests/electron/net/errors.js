// Failures: Chromium's error names, connections cut short, and what the constructor refuses.
const { app, net } = require('electron');
const { serve, head, reply } = require('./_server');
const { exchange } = require('./_exchange');

app.whenReady().then(async () => {
  const origin = await serve((request, socket) => {
    if (request.url === '/drop') return socket.destroy();
    if (request.url === '/cut') {
      head(socket, '200 OK', { 'Content-Length': 1000000 });
      return socket.end(Buffer.alloc(200000));
    }
    if (request.url === '/cut-chunked') {
      head(socket, '200 OK', { 'Transfer-Encoding': 'chunked' });
      return socket.end(Buffer.concat([Buffer.from('30d40\r\n'), Buffer.alloc(200000), Buffer.from('\r\n')]));
    }
    return reply(socket, '200 OK', {}, 'ok');
  });
  // A port nothing listens on: one the OS gave a server that has closed.
  const closed = await new Promise((resolve) => {
    const server = require('node:net').createServer().listen(0, '127.0.0.1', () => {
      const { port } = server.address();
      server.close(() => resolve(port));
    });
  });

  await exchange('refused', `http://127.0.0.1:${closed}/`);
  // Too long for a host name, so that nobody is asked about it.
  await exchange('no such host', `http://${'a'.repeat(64)}/`);
  await exchange('an unsafe port', 'http://127.0.0.1:1/');
  await exchange('no answer', `${origin}/drop`);
  for (const path of ['/cut', '/cut-chunked']) {
    let length = 0;
    await exchange(`cut short, ${path}`, origin + path, { respond: (r) => r.on('data', (chunk) => (length += chunk.length)) });
    console.log(`${length} bytes came`);
  }

  // Headers the network stack sets itself.
  for (const [name, value] of [['Host', 'x.test'], ['Content-Length', '3'], ['Transfer-Encoding', 'chunked'], ['Keep-Alive', '5'], ['TE', 'x'], ['Trailer', 'x'], ['Upgrade', 'x'], ['Cookie2', 'x'], ['Proxy-Thing', 'x'], ['Connection', 'upgrade']]) {
    await exchange(`header ${name}`, { url: origin, headers: { [name]: value } });
  }

  const refused = {
    'another protocol': 'ftp://127.0.0.1/',
    'not a URL': 'nonsense',
    'redirect mode': { url: origin, redirect: 'sometimes' },
    'not a session': { url: origin, session: {} },
    'not a partition': { url: origin, partition: 1 },
    'a space in the path': { hostname: '127.0.0.1', path: '/a b' },
    'not headers': { url: origin, headers: 'x' },
    'a header name': { url: origin, headers: { 'a b': 'x' } },
    'a header value': { url: origin, headers: { a: 'x\ny' } },
    'no header value': { url: origin, headers: { a: null } },
  };
  for (const [name, options] of Object.entries(refused)) await exchange(name, options);

  const attempt = (name, run) => {
    try {
      run();
      console.log(name, 'did not throw');
    } catch (err) {
      console.log(name, `${err.name}: ${err.message}`);
    }
  };
  const request = net.request(origin);
  attempt('getHeader()', () => request.getHeader());
  attempt('removeHeader()', () => request.removeHeader());
  attempt('setHeader(1)', () => request.setHeader(1, 'x'));
  attempt('followRedirect()', () => request.followRedirect());
  request.write('x');
  attempt('setHeader after write', () => request.setHeader('a', 'b'));
  attempt('removeHeader after write', () => request.removeHeader('a'));
  app.exit(0);
});
