// A rejection handled two microtask hops later, in the same checkpoint, is not unhandled.
const p = Promise.reject(new Error('handled later'));
Promise.resolve()
  .then(() => {})
  .then(() => p.catch(() => console.log('caught')));
