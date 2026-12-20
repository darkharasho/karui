// exit: 1
// stderr-contains: Error: boom
console.log('before');
throw new Error('boom');
