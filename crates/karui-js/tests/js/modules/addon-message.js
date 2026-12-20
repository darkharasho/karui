// rustron-only
try {
  require('./fixtures/addon/fake.node');
} catch (err) {
  console.log(err.message);
}
