'use strict';
// A small HTTP/1.1 server on a plain socket, so that a case can also cut a response short, which
// KarUI's node:http (whole responses only) cannot. One request per connection.
const net = require('node:net');

// `handler(request, socket)` gets `{ method, url, headers, body }` and answers with `reply`, or
// writes to the socket itself. Resolves to the server's `http://127.0.0.1:<port>`.
function serve(handler) {
  const server = net.createServer((socket) => {
    let received = Buffer.alloc(0);
    socket.on('error', () => {});
    socket.on('data', function onData(chunk) {
      received = Buffer.concat([received, chunk]);
      const end = received.indexOf('\r\n\r\n');
      if (end < 0) return;
      const [first, ...lines] = received.toString('latin1', 0, end).split('\r\n');
      const [method, url] = first.split(' ');
      const headers = Object.fromEntries(
        lines.map((line) => [line.slice(0, line.indexOf(':')).toLowerCase(), line.slice(line.indexOf(':') + 1).trim()]),
      );
      const body = received.subarray(end + 4);
      if (body.length < Number(headers['content-length'] ?? 0)) return;
      socket.removeListener('data', onData);
      // Still read, so that the client's end of the connection is noticed.
      socket.on('data', () => {});
      handler({ method, url, headers, body: body.toString() }, socket);
    });
  });
  return new Promise((resolve) => {
    server.listen(0, '127.0.0.1', () => resolve(`http://127.0.0.1:${server.address().port}`));
  });
}

// The head of a response: `status` such as '200 OK', `headers` an object or a list of pairs.
function head(socket, status, headers = {}) {
  const pairs = Array.isArray(headers) ? headers : Object.entries(headers);
  const lines = [...pairs, ['Connection', 'close']].map(([name, value]) => `${name}: ${value}\r\n`);
  socket.write(`HTTP/1.1 ${status}\r\n${lines.join('')}\r\n`);
}

function reply(socket, status, headers, body = '') {
  const pairs = Array.isArray(headers) ? headers : Object.entries(headers);
  head(socket, status, [...pairs, ['Content-Length', Buffer.byteLength(body)]]);
  socket.end(body);
}

// `text` without the ports the OS picked: `origins` maps a name to a server's URL.
function hidePorts(text, origins) {
  for (const [name, origin] of Object.entries(origins)) text = text.replaceAll(origin, `<${name}>`);
  return text;
}

module.exports = { serve, head, reply, hidePorts };
