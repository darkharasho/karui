const keepAlive = setTimeout(() => {}, 5000);

const controller = new AbortController();
const { signal } = controller;
console.log(signal.aborted, signal.reason);
signal.addEventListener('abort', (event) => console.log('abort event', event.type, event.target === signal));
signal.onabort = () => console.log('onabort');
controller.abort();
console.log(signal.aborted, signal.reason instanceof DOMException, signal.reason.name);
try {
  signal.throwIfAborted();
} catch (err) {
  console.log('thrown', err.name);
}

const already = AbortSignal.abort('why');
console.log(already.aborted, already.reason);

const a = new AbortController();
const b = new AbortController();
const any = AbortSignal.any([a.signal, b.signal]);
any.addEventListener('abort', () => console.log('any aborted', any.reason));
b.abort('b reason');
a.abort('a reason');
console.log(any.aborted, any.reason);

const timed = AbortSignal.timeout(10);
console.log(timed.aborted);
timed.addEventListener('abort', () => {
  console.log('timeout', timed.reason.name, timed.reason instanceof DOMException, timed.reason.message);
  clearTimeout(keepAlive);
});

const target = new EventTarget();
const once = () => console.log('once listener');
target.addEventListener('ping', once, { once: true });
target.addEventListener('ping', { handleEvent: (e) => console.log('handleEvent', e.type) });
console.log(target.dispatchEvent(new Event('ping')));
target.dispatchEvent(new Event('ping'));
const cancelable = new Event('x', { cancelable: true });
target.addEventListener('x', (e) => e.preventDefault());
console.log(target.dispatchEvent(cancelable), cancelable.defaultPrevented);
console.log(new DOMException('m', 'AbortError').code, new DOMException('m').name);
