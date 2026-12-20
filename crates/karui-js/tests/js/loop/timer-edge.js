'use strict';
// Node's Timeout edge cases (test-timers-non-integer-delay.js, -user-call.js, -unref.js and the
// duration warning tests): fractional delays are truncated for scheduling, the callback is
// called without its own .apply/.call, ref/unref on a foreign `this` do nothing, and bad
// durations emit a warning (negative and NaN only once per process).
const t = setInterval(() => {}, 1);
console.log(t.unref.call({}) !== undefined, t.ref.call({}) !== undefined, t.hasRef.call({}));
t.unref();
clearInterval(t);

process.on('warning', (w) => console.log('warning', w.name, JSON.stringify(w.message)));
clearTimeout(setTimeout(() => {}, 2 ** 31));
clearTimeout(setTimeout(() => {}, 2 ** 31));
clearTimeout(setTimeout(() => {}, -1));
clearTimeout(setTimeout(() => {}, -2));
clearTimeout(setTimeout(() => {}, NaN));
clearTimeout(setTimeout(() => {}, 'x'));
clearTimeout(setTimeout(() => {}));

// Inside a timer callback, immediates run before the next timers.
setTimeout(() => {
  const fn = (...args) => console.log('called', args.join(' '));
  fn.call = 'not a function';
  fn.apply = 'also not a function';
  setImmediate(fn, 'immediate');

  const order = [];
  setTimeout(() => order.push(1), 1);
  setTimeout(() => order.push(2), 1.8);
  setTimeout(() => order.push(3), 1.1);
  setTimeout(() => order.push(4), 1);
  setTimeout(fn, 1, 'timeout');
  const interval = setInterval((...args) => {
    clearInterval(interval);
    fn(...args);
  }, 1, 'interval');
  setTimeout(() => console.log('order', order.join()), 2);
}, 0);
