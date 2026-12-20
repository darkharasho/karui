console.log(global === globalThis, typeof CustomEvent, Object.getOwnPropertyDescriptor(globalThis, 'global').enumerable);
const target = new EventTarget();
target.addEventListener('ping', (e) => console.log(e.type, e.detail, e instanceof Event, e instanceof CustomEvent));
target.dispatchEvent(new CustomEvent('ping', { detail: { n: 1 } }));
console.log(new CustomEvent('x').detail, String(new CustomEvent('x')));
try {
  new CustomEvent();
} catch (err) {
  console.log(err.name, err.code);
}
