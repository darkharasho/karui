// require() of the ES module that is importing this one: a cycle Node refuses.
try {
  const a = require('./a.mjs');
  console.log('b got', Object.keys(a));
} catch (err) {
  const message = err.message.split(__dirname).join('<dir>').replace(/\\/g, '/');
  console.log(err.code, message.slice(0, message.indexOf(' (from ')));
}
module.exports = 'B';
