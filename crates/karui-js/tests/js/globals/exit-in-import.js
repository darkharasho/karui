// exit: 5
// process.exit in an ES module that import() evaluates still stops everything.
process.on('exit', (code) => console.log('exit', code));
import('./fixtures/exit-5.mjs').then(
  () => console.log('resolved never'),
  (err) => console.log('rejected never', err),
);
