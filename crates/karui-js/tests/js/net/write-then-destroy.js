'use strict';
// A write goes to the OS during the call, as libuv's uv_try_write does, so data written just
// before destroy() still arrives. (Behind Node's test-net-error-twice.js on Windows.)
const net = require('net');

const server = net.createServer((conn) => {
  let got = '';
  conn.setEncoding('utf8');
  conn.on('data', (d) => (got += d));
  conn.on('end', () => {
    console.log('server got', JSON.stringify(got));
    server.close();
  });
  conn.on('error', (e) => console.log('server error', e.code));
});
server.listen(0, () => {
  const client = net.connect(server.address().port, () => {
    client.write('hello');
    client.destroy();
  });
  client.on('close', () => console.log('client closed'));
});
