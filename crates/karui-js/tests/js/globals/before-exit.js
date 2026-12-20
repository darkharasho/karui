// exit: 9
// 'beforeExit' fires when the loop is empty; work it schedules keeps the process going. 'exit'
// listeners can change the exit code.
let rounds = 0;
process.on('beforeExit', (code) => {
  console.log('beforeExit', code, rounds);
  if (rounds++ < 2) setTimeout(() => console.log('timer', rounds), 1);
});
process.on('exit', (code) => {
  console.log('exit', code);
  process.exitCode = 9;
});
process.exitCode = 2;
