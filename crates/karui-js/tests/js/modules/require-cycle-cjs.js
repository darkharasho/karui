// require() of an ES module whose CommonJS import require()s it back.
const a = require('./fixtures/cycle/a.mjs');
console.log('main', a.x);
// The same for an ES module loaded by import() that require()s itself as it evaluates.
import('./fixtures/cycle/self.mjs').then((ns) => console.log('self done', ns.done));
