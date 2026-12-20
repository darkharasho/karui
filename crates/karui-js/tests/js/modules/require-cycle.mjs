// An ES module whose CommonJS import require()s it back, and an ES module require()ing itself:
// both are ERR_REQUIRE_CYCLE_MODULE, as in Node.
import { createRequire } from 'node:module';
import { x } from './fixtures/cycle/a.mjs';

console.log('main', x);
const require = createRequire(import.meta.url);
try {
  require(import.meta.filename);
  console.log('no error');
} catch (err) {
  console.log(err.code, err.message.includes(`ES Module ${import.meta.filename} in a cycle.`));
}
