// require()s itself while it evaluates.
import { createRequire } from 'node:module';

const require = createRequire(import.meta.url);
try {
  require(import.meta.filename);
  console.log('self: no error');
} catch (err) {
  console.log('self:', err.code);
}
export const done = true;
