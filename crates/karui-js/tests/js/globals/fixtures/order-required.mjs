process.nextTick(() => console.log('require tick'));
Promise.resolve()
  .then(() => console.log('require promise'))
  .then(() => console.log('require promise2'));
