// An 'unhandledRejection' listener makes the rejection non-fatal.
process.on('unhandledRejection', (reason, promise) => {
  console.log('unhandled', reason.message, promise instanceof Promise);
});
Promise.reject(new Error('nope'));
setTimeout(() => console.log('still running'), 1);
