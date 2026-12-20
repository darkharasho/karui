// process.nextTick runs before promise jobs; ticks queued by a tick run in the same drain, and a
// tick queued by a promise job runs after the promise jobs drain, as in Node.
Promise.resolve()
  .then(() => {
    console.log('p1');
    process.nextTick(() => console.log('tick-in-p1'));
  })
  .then(() => console.log('p2'))
  .then(() => console.log('p3'));
process.nextTick(() => {
  console.log('t1');
  Promise.resolve().then(() => console.log('p-in-t1'));
  process.nextTick(() => console.log('t-in-t1'));
});
process.nextTick(() => console.log('t2'));
queueMicrotask(() => console.log('qm'));
setTimeout(() => {
  Promise.resolve().then(() => console.log('tp1'));
  process.nextTick(() => console.log('tt1'));
  console.log('timer');
  setImmediate(() => {
    Promise.resolve().then(() => console.log('ip1'));
    process.nextTick(() => console.log('it1'));
    console.log('immediate');
  });
}, 1);
console.log('main');
