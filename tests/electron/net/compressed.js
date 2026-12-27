// A small body that unpacks to 512 MB is unpacked only as fast as the consumer reads it.
const { app } = require('electron');
const zlib = require('node:zlib');
const { serve, reply } = require('./_server');
const { exchange } = require('./_exchange');

// 512 MB of zeros in 809 bytes of brotli: node:zlib has no brotli in KarUI.
const hex = (text) => Buffer.from(text, 'hex');
const UNIT = 'effff8ffff078004401c1680eefd1fffffff00900088c302d0bdffe3ffff1f001200715800baf77ffcffff034002200e0b40f7fe8f'
  + 'ffff7f004800c46101e8defff1ffff0f000980382c00ddfb3ffeffff012001108705a07bffc7ffff3f002400e2b00074';
const br = Buffer.concat([
  hex('cbffff3f002400e2b14072'),
  ...Array(7).fill(hex(UNIT)),
  hex(`${UNIT.slice(0, UNIT.indexOf('3ffeffff01'))}bffcffff032001108705a07bff07`),
]);
const bodies = { br, gzip: zlib.gzipSync(Buffer.alloc(64 * 1024 * 1024)), 'br, gzip': zlib.gzipSync(br) };
const LIMIT = 100 * 1024 * 1024;

app.whenReady().then(async () => {
  const origin = await serve((request, socket) => {
    const encoding = decodeURIComponent(request.url.slice(1));
    reply(socket, '200 OK', { 'Content-Encoding': encoding }, bodies[encoding]);
  });
  for (const encoding of Object.keys(bodies)) {
    const before = process.memoryUsage().rss;
    let most = 0;
    let length = 0;
    await exchange(encoding, `${origin}/${encodeURIComponent(encoding)}`, {
      // Reads a little, waits, and reads a little more.
      respond(response, request) {
        const watch = setInterval(() => (most = Math.max(most, process.memoryUsage().rss)), 5);
        response.on('data', (chunk) => {
          length += chunk.length;
          response.pause();
          setTimeout(() => response.resume(), 50);
        });
        setTimeout(() => {
          clearInterval(watch);
          request.abort();
        }, 1000);
      },
    });
    const grown = most - before;
    console.log('read some:', length > 0, 'memory stayed low:', grown < LIMIT);
    if (grown >= LIMIT) console.error(`${encoding}: ${Math.round(grown / 1024 / 1024)} MB more`);
  }
  app.exit(0);
});
