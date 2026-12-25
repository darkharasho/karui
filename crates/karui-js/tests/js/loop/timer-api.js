// The Timeout and Immediate objects, argument passing, clearing by id, queueMicrotask, and the
// global property descriptors that let fake-timer libraries replace the functions. Each step
// starts from the previous one's callback, so the output order doesn't depend on timing.
for (const name of ['setTimeout', 'setInterval', 'setImmediate', 'clearTimeout', 'clearInterval',
  'clearImmediate', 'queueMicrotask']) {
  const d = Object.getOwnPropertyDescriptor(globalThis, name);
  console.log(name, typeof d.value, d.writable, d.enumerable, d.configurable);
}

const t = setTimeout(function (a, b) {
  console.log('args', a, b, this === t);
  immediates();
}, 1, 'x', 2);
console.log('hasRef', t.hasRef(), t.unref() === t, t.hasRef(), t.ref() === t, t.hasRef());
console.log('id is a number', typeof t[Symbol.toPrimitive]() === 'number', +t > 0);

const byId = setTimeout(() => console.log('cleared by id: never'), 1);
clearTimeout(+byId);
const cleared = setTimeout(() => console.log('cleared: never'), 1);
clearTimeout(cleared);
clearTimeout(undefined);
clearTimeout(null);

queueMicrotask(() => console.log('microtask'));

try {
  setTimeout('code');
} catch (err) {
  console.log(err.name, err.code, err.message);
}
try {
  queueMicrotask(1);
} catch (err) {
  console.log(err.name, err.code, err.message);
}

function immediates() {
  const im = setImmediate(function (v) {
    console.log('immediate', v, this === im);
    ordering();
  }, 'arg');
  console.log('immediate hasRef', im.hasRef(), im.unref() === im, im.hasRef(), im.ref() === im);
  const gone = setImmediate(() => console.log('cleared immediate: never'));
  clearImmediate(gone);
}

function ordering() {
  // Timers of different lengths run in deadline order; equal ones in insertion order. The 55ms
  // gap means a preempted thread between the calls can't swap the long one with the short ones.
  setTimeout(() => console.log('order 3'), 60);
  setTimeout(() => console.log('order 1'), 5);
  setTimeout(() => console.log('order 2'), 5);

  // refresh() restarts the countdown. `late` is due at 100ms and would run before `sentinel`
  // (130ms) if refresh() did nothing; `restart` (50ms) refreshes it, so it can't run before
  // 150ms and `sentinel` comes first. The result depends only on the order of the deadlines,
  // not on how long anything takes. `sentinel` is armed first, then `restart`, then `late`, so
  // `restart` is always due before `late` however the loop is delayed.
  setTimeout(() => console.log('sentinel'), 130);
  let late;
  setTimeout(() => late.refresh(), 50);
  late = setTimeout(() => console.log('refreshed ran after sentinel'), 100);
}
