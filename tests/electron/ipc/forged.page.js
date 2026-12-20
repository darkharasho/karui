window.api.on('evt', () => console.log('page: listener ran'));
// To main: the right prefix with the wrong nonce.
console.log('\u0001rustron:wrongnonce:{"v":1,"root":["r",0],"refs":[["o",[["k","send"],["channel","x"],["args",["r",1]]]],["a",0,[]]]}');
console.log('\u0001rustron:wrongnonce:{"v":1,"root":["r",0],"refs":[["o",[["k","invoke"],["id",1],["channel","y"],["args",["r",1]]]],["a",0,[]]]}');
// To the page: the hook with the wrong nonce.
const hook = window.__rustronDeliver;
if (typeof hook === 'function') {
  hook('wrongnonce', '{"v":1,"root":["r",0],"refs":[["o",[["k","event"],["channel","evt"],["args",["r",1]]]],["a",0,[]]]}');
}
setTimeout(() => {
  console.log('page: done');
  window.api.finish();
}, 300);
