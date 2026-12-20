// exit: 1
// stderr-contains: Error: late
setTimeout(() => {
  throw new Error('late');
}, 1);
setTimeout(() => console.log('never'), 200);
