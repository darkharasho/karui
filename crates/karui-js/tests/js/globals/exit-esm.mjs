// exit: 5
// process.exit at the top level of the main ES module.
process.on('exit', (code) => console.log('exit', code));
Promise.resolve().then(() => console.log('job'));
await import('./fixtures/exit-5.mjs');
console.log('after never');
