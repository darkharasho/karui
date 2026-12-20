// Node only guarantees immediate-before-timeout when both are scheduled from inside a callback,
// so the order is checked inside a timer.
setTimeout(() => {
  setTimeout(() => console.log('timeout0'), 0);
  setImmediate(() => console.log('immediate'));
  Promise.resolve().then(() => console.log('micro'));
  console.log('sync');
}, 0);
