// spawn: the child's argv and env, its stdout, and the order of the events. Data and 'exit' can
// come in either order (the child's exit and its pipe are separate), so the output is printed in
// the order of the events that are causally ordered: 'spawn', then 'exit', then 'close'.
const { spawn, ChildProcess } = require('child_process');

const script = `
console.log(JSON.stringify(process.argv.slice(1)));
console.log(process.env.ONLY, process.env.HOME, process.env.PATH === undefined ? 'no PATH' : 'PATH');
`;
const child = spawn(process.execPath, ['-e', script, 'a b', 'c"d', '', 'e\\\\f'], {
  env: { ONLY: '1' },
});
console.log('instance', child instanceof ChildProcess, typeof child.pid, child.exitCode, child.signalCode);
console.log('stdio', child.stdio.length, child.stdio[0] === child.stdin, child.stdio[1] === child.stdout);
console.log('spawnfile', child.spawnfile === process.execPath, child.spawnargs.length);

const events = [];
let out = '';
child.stdout.setEncoding('utf8');
child.stdout.on('data', (chunk) => {
  if (!events.includes('spawn')) events.push('data before spawn');
  out += chunk;
});
child.stderr.on('data', (chunk) => events.push(`stderr ${chunk}`));
child.on('spawn', () => events.push('spawn'));
child.on('exit', (code, signal) => events.push(`exit ${code} ${signal}`));
child.on('close', (code, signal) => {
  events.push(`close ${code} ${signal}`);
  console.log(events.join('\n'));
  const expected = process.platform === 'win32' ? 'PATH' : 'no PATH';
  process.stdout.write(out.replace(expected, 'PATH as on this platform'));
  console.log('after', child.exitCode, child.signalCode, child.killed);
});
