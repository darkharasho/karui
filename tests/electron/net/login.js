// `login`: a server that asks for a name and password.
const { app } = require('electron');
const { serve, reply } = require('./_server');
const { exchange } = require('./_exchange');

app.whenReady().then(async () => {
  // Chromium remembers credentials that worked, per origin, so each part has its own server.
  const guarded = () => serve((request, socket) => {
    const given = request.headers.authorization;
    const basic = `Basic ${Buffer.from('user:pass:word').toString('base64')}`;
    if (given === basic) return reply(socket, '200 OK', {}, 'welcome');
    return reply(socket, '401 Unauthorized', { 'WWW-Authenticate': 'Basic realm="the realm"' }, `refused ${given}`);
  });
  const login = (...answers) => (request) => request.on('login', ({ port, ...info }, callback) => {
    console.log('login', JSON.stringify(info), typeof port);
    callback(...(answers.shift() ?? []));
  });
  await exchange('nobody listens', await guarded());
  await exchange('no answer', await guarded(), { setup: login([]) });
  await exchange('the right one', await guarded(), { setup: login(['user', 'pass:word']) });
  await exchange('the wrong one, then none', await guarded(), { setup: login(['user', 'wrong'], []) });
  app.exit(0);
});
