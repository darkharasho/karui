// Range requests, as electron-updater's differential download makes them: one range and several.
const { app } = require('electron');
const { serve, reply } = require('./_server');
const { exchange } = require('./_exchange');

const FILE = '0123456789abcdefghij';

app.whenReady().then(async () => {
  const origin = await serve((request, socket) => {
    const ranges = request.headers.range.slice('bytes='.length).split(', ').map((r) => r.split('-').map(Number));
    if (ranges.length === 1) {
      const [[from, to]] = ranges;
      return reply(socket, '206 Partial Content', { 'Content-Range': `bytes ${from}-${to}/${FILE.length}` }, FILE.slice(from, to + 1));
    }
    const parts = ranges.map(([from, to]) => `--cut\r\nContent-Range: bytes ${from}-${to}/${FILE.length}\r\n\r\n${FILE.slice(from, to + 1)}\r\n`);
    return reply(socket, '206 Partial Content', { 'Content-Type': 'multipart/byteranges; boundary=cut' }, `${parts.join('')}--cut--\r\n`);
  });
  const respond = (response) => {
    const { 'content-range': range, 'content-type': type, 'content-length': length } = response.headers;
    console.log(JSON.stringify({ range, type, length }));
    response.setEncoding('utf8');
    response.on('data', (text) => console.log(JSON.stringify(text)));
  };
  await exchange('one range', { url: origin, headers: { Range: 'bytes=2-5' } }, { respond });
  await exchange('several ranges', { url: origin, headers: { range: 'bytes=0-1, 5-7, 18-19' } }, { respond });
  app.exit(0);
});
