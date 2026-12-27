// `net.request`: options, headers, bodies, content decoding, a 20 MB download and backpressure.
const { app, net, session } = require('electron');
const crypto = require('node:crypto');
const zlib = require('node:zlib');
const { serve, head, reply } = require('./_server');
const { exchange } = require('./_exchange');

const HELLO = Buffer.from('hello '.repeat(5000));
const encoded = {
  gzip: zlib.gzipSync(HELLO),
  'x-gzip': zlib.gzipSync(HELLO),
  // `deflate` is zlib's format, but some servers send the bare one.
  deflate: zlib.deflateSync(HELLO),
  'deflate-raw': zlib.deflateRawSync(HELLO),
  br: Buffer.from('Gy91+I2Ubt5EVYaWbCBvcVscgJwNIA4=', 'base64'),
  // A gzip stream that ends early, one with more behind it, and something else altogether.
  'gzip-cut': zlib.gzipSync(HELLO).subarray(0, -8),
  'gzip-more': Buffer.concat([zlib.gzipSync(HELLO), Buffer.from('more')]),
  'gzip-not': HELLO,
  // An encoding nobody knows is left alone.
  unknown: HELLO,
};
const BIG = 20 * 1024 * 1024;
const FLOOD = 64 * 1024 * 1024;
const block = Buffer.alloc(64 * 1024, 'karui net ');

// Writes `total` bytes as fast as the socket takes them; `sent()` is how many it has taken.
function pour(socket, total) {
  let sent = 0;
  const more = () => {
    while (sent < total && !socket.destroyed) {
      const piece = block.subarray(0, Math.min(block.length, total - sent));
      sent += piece.length;
      if (!socket.write(piece)) return socket.once('drain', more);
    }
    socket.end();
  };
  more();
  return () => sent;
}

let flooded;

try {
  net.request('http://127.0.0.1:2222/');
} catch (err) {
  console.log('before ready:', err.message);
}

app.whenReady().then(async () => {
  const origin = await serve((request, socket) => {
    const [path, query] = request.url.split('?');
    if (path === '/echo') {
      const { 'user-agent': agent, 'content-type': type, 'x-one': one, 'x-two': two, 'content-length': length } = request.headers;
      const { method, url, body } = request;
      return reply(socket, '200 OK', { 'Content-Type': 'application/json' }, JSON.stringify({ method, url, agent, type, one, two, length, body }));
    }
    if (path === '/headers') {
      return reply(socket, '200 Just Fine', [['X-Multi', 'a'], ['Set-Cookie', 'a=1'], ['X-Multi', 'b'], ['Set-Cookie', 'b=2'], ['ETag', 'one'], ['ETag', 'two']]);
    }
    if (path === '/encoded') {
      const body = encoded[query];
      head(socket, '200 OK', { 'Content-Encoding': query.replace(/^(gzip|deflate)-.*/, '$1'), 'Content-Length': body.length });
      return socket.end(body);
    }
    if (path === '/accepts') return reply(socket, '200 OK', {}, request.headers['accept-encoding'].replace(', zstd', ''));
    if (path === '/big') {
      head(socket, '200 OK', { 'Content-Length': BIG });
      return pour(socket, BIG);
    }
    if (path === '/flood') {
      head(socket, '200 OK', { 'Content-Length': FLOOD });
      flooded = pour(socket, FLOOD);
      return undefined;
    }
    return reply(socket, '404 Not Found', {}, 'no such page');
  });

  await exchange('a URL', `${origin}/echo`, { setup: (r) => r.setHeader('User-Agent', 'karui-test') });
  const { port } = new URL(origin);
  const updater = session.fromPartition('electron-updater', { cache: false });
  const headers = { 'User-Agent': 'electron-builder', 'X-One': 1, 'X-Two': 'gone' };
  // As electron-updater asks: the parts of the URL, a session and a list of headers.
  await exchange('parts', { protocol: 'http:', hostname: '127.0.0.1', port, path: '/echo?a=b', headers, session: updater, redirect: 'manual' }, {
    setup(r) {
      r.removeHeader('x-two');
      console.log(r.getHeader('X-ONE'), r.getHeader('x-two'));
    },
  });
  const post = { method: 'post', url: `${origin}/echo`, headers: { 'User-Agent': 'karui-test', 'Content-Type': 'text/plain' } };
  await exchange('POST', post, { body: 'some text' });
  await exchange('POST with no body', post);
  await exchange('an HTTP error is a response', `${origin}/missing`);

  await exchange('response headers', `${origin}/headers`, {
    respond(response) {
      const { 'x-multi': multi, 'set-cookie': cookies, etag } = response.headers;
      console.log(JSON.stringify({ multi, cookies, etag }), response.httpVersion);
      response.resume();
    },
  });

  for (const name of Object.keys(encoded)) {
    const body = await exchange(name, `${origin}/encoded?${name}`, {
      setup: (r) => r.on('response', ({ headers: h }) => console.log(h['content-encoding'], h['content-length'] === String(encoded[name].length))),
    });
    // How much of a cut stream comes out depends on the decoder.
    if (name === 'gzip-cut') console.log('a start of it:', body.length > 0 && HELLO.subarray(0, body.length).equals(body));
    else if (name !== 'gzip-not') console.log('decoded:', body.equals(HELLO));
  }
  await exchange('what it accepts', `${origin}/accepts`);
  await exchange('what a range accepts', { url: `${origin}/accepts`, headers: { Range: 'bytes=0-' } });
  await exchange('an encoding not asked for', { url: `${origin}/encoded?gzip`, headers: { 'Accept-Encoding': 'identity' } });

  const hash = crypto.createHash('sha512');
  let length = 0;
  await exchange('20 MB', `${origin}/big`, {
    respond: (response) => response.on('data', (chunk) => {
      hash.update(chunk);
      length += chunk.length;
    }),
  });
  console.log(length === BIG, hash.digest('base64'));

  // A consumer that stops reading stops the sender, long before the 64 MB are through.
  await exchange('a slow consumer', `${origin}/flood`, {
    respond(response, request) {
      response.once('data', () => {
        response.pause();
        setTimeout(() => {
          console.log('held back:', flooded() < FLOOD / 2);
          request.abort();
        }, 1000);
      });
    },
  });
  app.exit(0);
});
