// require() of an ES module that imports the ES module importing this one: a cycle through c.
try {
  const c = require('./c.mjs');
  console.log('b got c', Object.keys(c));
} catch (err) {
  console.log('b:', err.code, err.message.split(__dirname).join('<dir>').replace(/\\/g, '/'));
}
module.exports = 'B';
