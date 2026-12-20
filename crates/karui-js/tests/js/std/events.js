const events = require('events');
const { EventEmitter, once, on, errorMonitor } = events;

console.log(events === EventEmitter, events.EventEmitter === EventEmitter, typeof events.captureRejections);
console.log(process instanceof EventEmitter, EventEmitter.defaultMaxListeners);

const e = new EventEmitter();
const order = [];
e.on('x', (v) => order.push(`a${v}`));
e.prependListener('x', (v) => order.push(`p${v}`));
e.once('x', (v) => order.push(`o${v}`));
e.prependOnceListener('x', (v) => order.push(`po${v}`));
e.emit('x', 1);
e.emit('x', 2);
console.log(order.join(' '), e.listenerCount('x'), EventEmitter.listenerCount(e, 'x'));

// Removing a listener during emit does not stop that emit's later listeners.
const seen = [];
function b() {
  seen.push('b');
}
e.on('y', () => {
  seen.push('a');
  e.removeListener('y', b);
});
e.on('y', b);
e.emit('y');
e.emit('y');
console.log(seen.join(' '), e.eventNames(), e.rawListeners('y').length);

// newListener / removeListener events.
const meta = new EventEmitter();
meta.on('newListener', (name) => console.log('newListener', name));
meta.on('removeListener', (name) => console.log('removeListener', name));
const fn = () => {};
meta.on('z', fn);
meta.off('z', fn);

// 'error' without a listener throws.
try {
  e.emit('error', new Error('bad'));
} catch (err) {
  console.log('thrown:', err.message);
}
try {
  e.emit('error', 'str');
} catch (err) {
  console.log('thrown:', err.code, err.message);
}
e.on(errorMonitor, (err) => console.log('monitor:', err.message));
e.on('error', (err) => console.log('handled:', err.message));
e.emit('error', new Error('later'));

// Max listeners and errors from listener validation.
try {
  e.on('x', 'not a function');
} catch (err) {
  console.log(err.code);
}
const m = new EventEmitter();
m.setMaxListeners(1);
console.log(m.getMaxListeners());

(async () => {
  const a = new EventEmitter();
  setTimeout(() => a.emit('ready', 1, 2), 1);
  console.log('once:', await once(a, 'ready'));

  const ac = new AbortController();
  const p = once(a, 'never', { signal: ac.signal });
  ac.abort();
  try {
    await p;
  } catch (err) {
    console.log('aborted:', err.name, err.code);
  }

  const failing = new EventEmitter();
  setTimeout(() => failing.emit('error', new Error('rejected')), 1);
  try {
    await once(failing, 'done');
  } catch (err) {
    console.log('once error:', err.message);
  }

  const it = new EventEmitter();
  setTimeout(() => {
    it.emit('data', 'a');
    it.emit('data', 'b');
    it.emit('end');
  }, 1);
  const got = [];
  const ac2 = new AbortController();
  it.once('end', () => ac2.abort());
  try {
    for await (const [v] of on(it, 'data', { signal: ac2.signal })) got.push(v);
  } catch (err) {
    console.log('on:', got, err.name);
  }

  class Sub extends EventEmitter {}
  const s = new Sub({ captureRejections: true });
  s.on('error', (err) => console.log('captured:', err.message));
  s.on('go', async () => {
    throw new Error('async boom');
  });
  s.emit('go');
  await new Promise((r) => setTimeout(r, 5));
  console.log(events.listenerCount(s, 'go'), events.getEventListeners(s, 'go').length);
})();

// events.once rejects on abort even if an earlier abort listener stops propagation.
{
  const ac = new AbortController();
  ac.signal.addEventListener('abort', (e) => e.stopImmediatePropagation());
  const p = once(new EventEmitter(), 'never', { signal: ac.signal });
  ac.abort();
  p.then(() => console.log('stopped: resolved'), (err) => console.log('stopped: rejected', err.name));
}
