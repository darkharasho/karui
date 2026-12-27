// karui-only: Electron 44.8.0 forwards `Authorization` to another origin (measured: other port and
// other host, with 'follow' and with followRedirect()); KarUI drops it, as the Fetch standard does
const { app } = require('electron');
const { serve, reply } = require('./_server');
const { exchange } = require('./_exchange');

app.whenReady().then(async () => {
  const other = await serve((request, socket) => reply(socket, '200 OK', {}, `other: ${request.headers.authorization}`));
  const origin = await serve((request, socket) => {
    if (request.url === '/end') return reply(socket, '200 OK', {}, `same: ${request.headers.authorization}`);
    // `/back` comes from the other host name of the same server.
    return reply(socket, '302 Found', { Location: decodeURIComponent(request.url.slice(1)) });
  });
  const show = () => '<url>';
  const quiet = { show: (text) => (text.startsWith('http') ? show() : text) };
  const otherHost = origin.replace('127.0.0.1', 'localhost');
  const places = { 'same origin': '/end', 'other port': `${other}/x`, 'other host': `${otherHost}/end` };
  for (const [name, location] of Object.entries(places)) {
    const url = `${origin}/${encodeURIComponent(location)}`;
    const headers = { authorization: 'Bearer secret' };
    await exchange(`${name}, follow`, { url, headers }, quiet);
    await exchange(`${name}, followRedirect()`, { url, headers, redirect: 'manual' }, {
      ...quiet,
      setup: (r) => r.on('redirect', () => r.followRedirect()),
    });
  }
  app.exit(0);
});
