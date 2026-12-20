// exit: 3
console.log(typeof process.hrtime.bigint());
console.log(process.argv.length >= 2);
console.log(process.version);
console.log(process.versions.node);
console.log(typeof process.versions.rustron === 'string' || process.versions.rustron === undefined);
console.log(process.argv[1] === __filename, process.argv0.length > 0, typeof process.execPath);
console.log(process.platform === 'linux' || process.platform === 'win32' || process.platform === 'darwin');
console.log(['x64', 'arm64', 'ia32', 'arm'].includes(process.arch));
console.log(Number.isInteger(process.pid), Number.isInteger(process.ppid), process.pid !== process.ppid);
console.log(process.cwd() === __dirname);
console.log(String(process), Object.prototype.toString.call(process));

const [s, ns] = process.hrtime();
console.log(Number.isInteger(s), Number.isInteger(ns), ns < 1e9);
const diff = process.hrtime([s, ns]);
console.log(diff[0] >= 0 && diff[1] >= 0);
console.log(process.uptime() > 0);
const mem = process.memoryUsage();
console.log(mem.rss > 0, typeof mem.heapUsed, typeof mem.heapTotal, typeof mem.external, typeof mem.arrayBuffers);

console.log(typeof process.stdout.write, typeof process.stderr.write, typeof process.stdout.isTTY);
console.log(process.stdout.write('written\n'));

process.exitCode = 3;
console.log(process.exitCode);

Promise.resolve().then(() => console.log('promise'));
process.nextTick((a, b) => console.log('tick', a, b), 1, 2);
