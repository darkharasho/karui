// node:stream: pipeline through a Transform, finished, and stream/promises.
const stream = require('stream');
const { Readable, Writable, Duplex, Transform, PassThrough, pipeline, finished } = stream;
const promises = require('stream/promises');

console.log(typeof stream, stream.Stream === stream, stream.promises === promises);
console.log([Readable, Writable, Duplex, Transform, PassThrough].map((c) => c.name).join(' '));
console.log(new PassThrough() instanceof Duplex, new Duplex() instanceof Readable, new Readable() instanceof stream);

const upper = () =>
  new Transform({
    transform(chunk, encoding, callback) {
      callback(null, String(chunk).toUpperCase());
    },
  });

function collector(done) {
  let text = '';
  return new Writable({
    write(chunk, encoding, callback) {
      text += chunk;
      callback();
    },
    final(callback) {
      done(text);
      callback();
    },
  });
}

pipeline(
  Readable.from(['a', 'b']),
  upper(),
  collector((text) => console.log('collected', text)),
  (err) => {
    console.log('pipeline done', err);
    second();
  },
);

function second() {
  const failing = new Transform({
    transform(chunk, encoding, callback) {
      callback(new Error('boom'));
    },
  });
  pipeline(Readable.from(['x']), failing, collector(() => console.log('never')), (err) => {
    console.log('pipeline error', err.message);
    third();
  });
}

async function third() {
  await promises.pipeline(Readable.from(['p', 'q']), upper(), collector((text) => console.log('promises', text)));
  const pass = new PassThrough();
  finished(pass, (err) => console.log('finished', err));
  pass.resume();
  pass.end('z');
  const chunks = [];
  for await (const chunk of Readable.from([1, 2, 3])) chunks.push(chunk);
  console.log('async iterator', chunks);
  const r = new Readable({ read() {} });
  r.push('one');
  r.push(null);
  r.setEncoding('utf8');
  r.on('data', (d) => console.log('data', d));
  r.on('end', () => console.log('end'));
}
