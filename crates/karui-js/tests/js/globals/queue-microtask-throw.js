// exit: 1
// stderr-contains: Error: from queueMicrotask
// A queueMicrotask callback that throws is an uncaught exception, not an unhandled rejection.
process.on('exit', (code) => console.log('exit', code));
queueMicrotask(() => {
  throw new Error('from queueMicrotask');
});
