// exit: 5
// process.exit in an ES module that require() evaluates still stops everything.
process.on('exit', (code) => console.log('exit', code));
try {
  require('./fixtures/exit-5.mjs');
} catch (err) {
  console.log('caught never', err);
}
console.log('after never');
