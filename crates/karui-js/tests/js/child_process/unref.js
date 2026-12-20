// An unref'd child, and an unref'd pipe being read, do not keep the process alive: it exits
// while both children still run, so neither 'exit' listener runs.
const { spawn } = require('child_process');

const sleeper = 'setTimeout(() => {}, 3000)';

const quiet = spawn(process.execPath, ['-e', sleeper], { stdio: 'ignore' });
quiet.on('exit', () => console.log('quiet exited (unexpected)'));
quiet.unref();

const piped = spawn(process.execPath, ['-e', sleeper], { stdio: ['ignore', 'pipe', 'ignore'] });
piped.on('exit', () => console.log('piped exited (unexpected)'));
piped.stdout.on('data', () => console.log('data (unexpected)'));
piped.unref();
piped.stdout.unref();

// A ref'd timer still keeps the process alive as usual.
setTimeout(() => console.log('timer'), 20);
process.on('exit', () => console.log('parent exits'));
