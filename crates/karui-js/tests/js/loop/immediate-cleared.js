// The check phase runs only the immediates queued before it started; a cleared one doesn't make
// room for one queued during the phase. C waits for the next turn, after the timeout T, which is
// due by then.
const cleared = setImmediate(() => console.log('cleared: never'));
setImmediate(() => {
  console.log('B');
  setTimeout(() => console.log('T'), 1);
  const end = Date.now() + 10;
  while (Date.now() < end);
  setImmediate(() => console.log('C'));
});
clearImmediate(cleared);
