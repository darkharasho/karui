// The main ES module runs inside the microtask queue, as in Node: every promise job (chained ones
// too) runs before the first nextTick. ES modules evaluated by import() and require() follow.
process.nextTick(() => console.log('tick'));
Promise.resolve()
  .then(() => {
    console.log('promise');
    process.nextTick(() => console.log('tick-in-microtask'));
  })
  .then(() => console.log('promise2'));
queueMicrotask(() => console.log('qm'));

setTimeout(async () => {
  console.log('-- import()');
  await import('./fixtures/order.mjs');
  console.log('-- require()');
  const { createRequire } = await import('node:module');
  createRequire(import.meta.url)('./fixtures/order-required.mjs');
}, 1);
