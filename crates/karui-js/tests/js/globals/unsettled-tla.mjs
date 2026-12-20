// exit: 13
// stderr-contains: Warning: Detected unsettled top-level await at
process.on('exit', (code) => console.log('exit', code));
console.log('before');
await new Promise(() => {});
console.log('never');
