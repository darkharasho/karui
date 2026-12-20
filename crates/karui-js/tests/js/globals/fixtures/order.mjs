process.nextTick(() => console.log('import tick'));
Promise.resolve()
  .then(() => console.log('import promise'))
  .then(() => console.log('import promise2'));
