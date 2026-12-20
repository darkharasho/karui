// exit: 9
// stderr-contains: Error: fatal
// A fatal error emits 'exit' with code 1, and an 'exit' listener can still change the code.
process.on('exit', (code) => {
  console.log('exit', code, process.exitCode);
  process.exitCode = 9;
});
throw new Error('fatal');
