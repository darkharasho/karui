'use strict';

const os = require('os');
const win = process.platform === 'win32';

console.log(typeof os.homedir() === 'string');
console.log(os.EOL === (win ? '\r\n' : '\n'));
console.log(os.platform() === process.platform);
console.log(os.cpus().length > 0);

console.log(os.arch() === process.arch);
console.log(os.type() === ({ linux: 'Linux', win32: 'Windows_NT', darwin: 'Darwin' })[process.platform]);
console.log(typeof os.release() === 'string' && os.release().length > 0);
console.log(typeof os.hostname() === 'string' && os.hostname().length > 0);
console.log(require('node:os') === os);

const cpu = os.cpus()[0];
console.log(Object.keys(cpu).join(), Object.keys(cpu.times).join());
console.log(typeof cpu.model, typeof cpu.speed, Object.values(cpu.times).every((t) => Number.isInteger(t) && t >= 0));

const total = os.totalmem();
const free = os.freemem();
console.log(Number.isInteger(total) && total > 0, Number.isInteger(free) && free > 0, free <= total);

const user = os.userInfo();
console.log(Object.keys(user).join());
console.log(typeof user.username === 'string' && user.username.length > 0, typeof user.homedir);
console.log(win ? user.uid === -1 && user.shell === null : Number.isInteger(user.uid) && typeof user.shell === 'string');

// tmpdir and homedir follow the environment, as in Node.
const tmp = os.tmpdir();
console.log(typeof tmp === 'string' && tmp.length > 0);
if (win) {
  process.env.TEMP = 'C:\\some\\temp\\';
  console.log(os.tmpdir() === 'C:\\some\\temp');
  process.env.TEMP = 'C:\\';
  console.log(os.tmpdir() === 'C:\\');
  process.env.USERPROFILE = 'C:\\Users\\someone';
  console.log(os.homedir() === 'C:\\Users\\someone');
} else {
  process.env.TMPDIR = '/some/temp/';
  console.log(os.tmpdir() === '/some/temp');
  process.env.TMPDIR = '/';
  console.log(os.tmpdir() === '/');
  process.env.HOME = '/home/someone';
  console.log(os.homedir() === '/home/someone');
}
