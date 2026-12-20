// exit: 1
// stderr-contains: (Use `node --trace-uncaught ...` to show where the exception was thrown)
console.log('before');
throw 42;
