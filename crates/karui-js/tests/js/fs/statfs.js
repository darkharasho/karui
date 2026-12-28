'use strict';

// How much room a file system has, by each form.

const fs = require('fs');

const stats = fs.statfsSync('.');
console.log(stats.constructor.name, Object.entries(stats).map(([name, value]) => `${name}: ${typeof value}`).join(', '));
console.log('sizes:', stats.bsize > 0, stats.blocks >= stats.bfree, stats.bfree >= stats.bavail);
if (process.platform === 'linux') {
  // As coreutils has them.
  const told = require('child_process').execFileSync('stat', ['-f', '-c', '%s %S %b', '.'], { encoding: 'utf8' });
  const same = told.trim() === [stats.bsize, stats.frsize, stats.blocks].join(' ');
  if (!same) console.log('stat says', told.trim());
}

const fixed = ({ type, bsize, blocks }) => [type, bsize, blocks].join();
fs.statfs('.', (err, other) => {
  console.log('callback:', err, fixed(other) === fixed(stats));
  fs.promises.statfs(__filename).then(async (file) => {
    console.log('promise, of a file:', fixed(file) === fixed(fs.statfsSync(__filename)));
    await fs.promises.statfs('missing').catch((e) => console.log(e.code, e.syscall, e.path, e.message));
    try {
      fs.statfsSync('missing');
    } catch (e) {
      console.log(e.code, e.syscall, e.path, e.message);
    }
    try {
      fs.statfsSync(1);
    } catch (e) {
      console.log(e.code);
    }
  });
});
