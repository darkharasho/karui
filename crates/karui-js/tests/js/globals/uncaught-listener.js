// With an 'uncaughtException' listener, errors from callbacks are not fatal.
process.on('uncaughtException', (err, origin) => console.log('caught', err.message, origin));
process.on('exit', (code) => console.log('exit', code));
setTimeout(() => {
  throw new Error('from timer');
}, 1);
setTimeout(() => {
  process.nextTick(() => {
    throw new Error('from tick');
  });
}, 5);
setTimeout(() => {
  queueMicrotask(() => {
    throw new Error('from queueMicrotask');
  });
}, 10);
setTimeout(() => {
  Promise.reject(new Error('from rejection'));
}, 15);
setTimeout(() => console.log('still running'), 20);
