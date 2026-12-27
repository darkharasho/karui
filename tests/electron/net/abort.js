// `abort()` before, during and after a response; destroying the response.
const { app } = require('electron');
const { serve, head, reply } = require('./_server');
const { exchange } = require('./_exchange');

app.whenReady().then(async () => {
  let closed;
  const origin = await serve((request, socket) => {
    closed = new Promise((resolve) => socket.on('close', resolve));
    if (request.url === '/whole') return reply(socket, '200 OK', {}, 'whole');
    if (request.url === '/silent') return undefined;
    // The start of a body whose rest never comes.
    head(socket, '200 OK', { 'Content-Length': 1000000 });
    return socket.write(Buffer.alloc(200000));
  });

  await exchange('before the response', `${origin}/silent`, { setup: (r) => setTimeout(() => r.abort(), 200) });
  await closed;
  console.log('the server saw it');
  await exchange('at once', `${origin}/whole`, { setup: (r) => r.abort() });
  await exchange('in the body', `${origin}/part`, {
    respond: (response, request) => response.once('data', () => {
      request.abort();
      request.abort();
    }),
  });
  await closed;
  console.log('the server saw it');
  await exchange('after the end', `${origin}/whole`, {
    respond: (response, request) => response.on('data', () => {}).on('close', () => request.abort()),
  });
  await exchange('destroying the response', `${origin}/part`, {
    respond: (response) => response.once('data', () => response.destroy()),
  });
  app.exit(0);
});
