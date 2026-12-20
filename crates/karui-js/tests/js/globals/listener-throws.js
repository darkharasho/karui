// exit: 7
// stderr-contains: Error: from the listener
// An 'uncaughtException' listener that throws ends the process with code 7, as in Node.
process.on('uncaughtException', () => {
  throw new Error('from the listener');
});
throw new Error('first');
