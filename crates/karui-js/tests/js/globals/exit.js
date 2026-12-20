// exit: 4
// process.exit runs 'exit' listeners, skips `finally` blocks and stops everything else.
process.on('exit', (code) => console.log('exit', code, process.exitCode));
process.on('beforeExit', () => console.log('beforeExit never'));
setTimeout(() => console.log('timer never'), 1);
Promise.resolve().then(() => console.log('promise never'));
try {
  console.log('before');
  process.exit(4);
} finally {
  console.log('finally never');
}
