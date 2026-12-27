// What an app's own listeners throw is an uncaught exception, not an error of the request.
const { app, net } = require('electron');
const { serve, reply } = require('./_server');
const { exchange } = require('./_exchange');

process.on('uncaughtException', (err, origin) => console.log(`${origin}: ${err.message}`));

app.whenReady().then(async () => {
  const origin = await serve((request, socket) => {
    if (request.url === '/redirect') return reply(socket, '302 Found', { Location: '/end' });
    if (request.url === '/guarded') return reply(socket, '401 Unauthorized', { 'WWW-Authenticate': 'Basic realm="r"' }, 'refused');
    return reply(socket, '200 OK', {}, 'the body');
  });
  const throws = (event) => (request) => request.on(event, () => {
    throw new Error(`thrown by '${event}'`);
  });
  // Ends a request nobody attends to any more: its response unread, or its login unanswered.
  const abandoned = (event) => (request) => {
    throws(event)(request);
    setTimeout(() => {
      console.log('still waiting');
      request.abort();
    }, 500);
  };
  await exchange('response', `${origin}/end`, { setup: abandoned('response') });
  await exchange('redirect', `${origin}/redirect`, { setup: throws('redirect') });
  await exchange('redirect, manual', { url: `${origin}/redirect`, redirect: 'manual' }, { setup: throws('redirect') });
  await exchange('redirect, manual, followed', { url: `${origin}/redirect`, redirect: 'manual' }, {
    setup(request) {
      request.on('redirect', () => {
        request.followRedirect();
        throw new Error('thrown after followRedirect()');
      });
    },
  });
  await exchange('login', `${origin}/guarded`, { setup: abandoned('login') });
  // As is an error of the request that nobody listens for.
  const refused = net.request('http://127.0.0.1:1/');
  refused.on('close', () => console.log('closed'));
  refused.end();
  await new Promise((resolve) => setTimeout(resolve, 300));
  app.exit(0);
});
