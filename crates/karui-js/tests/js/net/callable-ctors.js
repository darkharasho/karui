'use strict';
// net.Socket, net.Server and http.Server work without `new`, and the servers reject options that
// are not an object. (Node's test-net-binary.js, test-net-server-try-ports.js, test-http-server.js.)
const net = require('net');
const http = require('http');

const socket = net.Socket();
console.log(socket instanceof net.Socket, socket instanceof net.Stream);
socket.destroy();
const server = net.Server();
console.log(server instanceof net.Server);
const httpServer = http.Server(() => {});
console.log(httpServer instanceof http.Server, httpServer instanceof net.Server,
            httpServer.listenerCount('request'));

class MyServer extends http.Server {}
console.log(new MyServer() instanceof http.Server);

for (const option of ['foo', 42, true]) {
  try {
    net.createServer(option);
    console.log('net accepted', option);
  } catch (e) {
    console.log('net', e.code);
  }
}
for (const option of ['foo', 42, true, []]) {
  try {
    new http.Server(option);
    console.log('http accepted', option);
  } catch (e) {
    console.log('http', e.code);
  }
}
