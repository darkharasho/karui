// A child's stdout is bytes: all 256 byte values arrive unchanged.
const { spawn } = require('child_process');

const child = spawn(process.execPath, [
  '-e',
  'process.stdout.write(Buffer.from(Array.from({ length: 256 }, (_, i) => i)))',
]);
const chunks = [];
child.stdout.on('data', (chunk) => chunks.push(chunk));
child.on('close', (code) => {
  const all = Buffer.concat(chunks);
  console.log('code', code, 'chunks are Buffers', chunks.every((c) => Buffer.isBuffer(c)));
  console.log('length', all.length);
  console.log('same bytes', all.every((b, i) => b === i));
});
