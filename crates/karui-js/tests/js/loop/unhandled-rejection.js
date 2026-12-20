// exit: 1
// stderr-contains: Error: nope
Promise.reject(new Error('nope'));
setTimeout(() => console.log('never'), 200);
