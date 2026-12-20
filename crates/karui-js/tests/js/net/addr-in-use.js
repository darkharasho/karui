// Listening twice on one port: the second server emits 'error' with EADDRINUSE.
'use strict';
const net = require('net');

const first = net.createServer();
first.listen(0, () => {
  const { port } = first.address();
  const second = net.createServer();
  let sync = true;
  second.on('error', (err) => {
    console.log('error', err instanceof Error, err.code, err.syscall, 'async', !sync);
    console.log('message', err.message === `listen EADDRINUSE: address already in use :::${port}`);
    console.log('fields', err.address, err.port === port, second.listening);
    first.close(() => console.log('first closed'));
  });
  second.listen(port);
  sync = false;
});
process.on('exit', (code) => console.log('exit', code));
