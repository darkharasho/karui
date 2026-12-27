// `net.request` and redirects: the policies, the method and body, and the headers that follow.
const { app } = require('electron');
const { serve, reply, hidePorts } = require('./_server');
const { exchange } = require('./_exchange');

const describe = ({ method, url, headers, body }) => {
  const { authorization, cookie, 'private-token': token, origin, 'content-type': type, 'content-length': length } = headers;
  return JSON.stringify({ method, url, authorization, cookie, token, origin, type, length, body });
};

app.whenReady().then(async () => {
  const other = await serve((request, socket) => reply(socket, '200 OK', {}, `other ${describe(request)}`));
  const origin = await serve((request, socket) => {
    const redirect = /^\/(\d+)\/(.*)$/.exec(request.url);
    if (redirect) return reply(socket, `${redirect[1]} Moved`, { Location: decodeURIComponent(redirect[2]) }, 'moved');
    if (request.url === '/loop') return reply(socket, '302 Found', { Location: '/loop' });
    if (request.url === '/nowhere') return reply(socket, '302 Found', {}, 'no location');
    return reply(socket, '200 OK', {}, describe(request));
  });
  const show = (text) => hidePorts(text, { origin, other });
  const to = (status, location) => `${origin}/${status}/${encodeURIComponent(location)}`;
  const headers = { 'User-Agent': 'karui-test', Authorization: 'Bearer secret', Cookie: 'a=b', 'Private-Token': 'custom' };

  for (const status of [301, 302, 303, 307, 308]) {
    const post = { method: 'POST', url: to(status, '/after'), headers: { 'Content-Type': 'text/plain', Origin: 'http://page.test' } };
    await exchange(`POST ${status}`, post, { body: 'abc', show });
  }
  await exchange('PUT 302', { method: 'PUT', url: to(302, '/after') }, { body: 'abc', show });

  await exchange('the same origin', { url: to(302, '/after?q=1#part'), headers }, { show });
  // Electron 44.8.0 sends `Authorization` on to the other origin, KarUI does not. So that both can
  // print the same, it is left out here; redirect-authorization.js is about it.
  const withoutAuthorization = (text) => show(text).replace('"authorization":"Bearer secret",', '');
  await exchange('another origin', { url: to(302, `${other}/x`), headers }, { show: withoutAuthorization });
  await exchange('another origin, POST 307', { method: 'POST', url: to(307, `${other}/x`), headers: { Origin: 'http://page.test' } }, { body: 'abc', show });
  await exchange('another origin, followRedirect()', { url: to(302, `${other}/x`), headers, redirect: 'manual' }, {
    show: withoutAuthorization,
    setup: (r) => r.on('redirect', () => r.followRedirect()),
  });

  const manual = { url: to(302, '/after'), redirect: 'manual' };
  await exchange('manual, not followed', manual, { show });
  // As electron-updater: abort, then make a new request.
  await exchange('manual, aborted', manual, { show, setup: (r) => r.on('redirect', () => r.abort()) });
  await exchange('manual, response headers', manual, {
    show,
    setup: (r) => r.on('redirect', (status, method, url, responseHeaders) => {
      console.log(JSON.stringify(responseHeaders));
      r.followRedirect();
    }),
  });
  await exchange('error', { url: to(302, '/after'), redirect: 'error' }, { show });
  await exchange('no Location', `${origin}/nowhere`, { show });
  await exchange('to a file', to(302, 'file:///etc/hosts'), { show });
  await exchange('to nonsense', to(302, 'http://['), { show });

  let count = 0;
  const log = console.log;
  console.log = (first, ...rest) => (first === 'redirect' ? count++ : log(first, ...rest));
  await exchange('a loop', `${origin}/loop`, { show });
  console.log(`${count} redirects`);
  app.exit(0);
});
