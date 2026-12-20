'use strict';
// Arguments that aren't strings are converted with String(), once, as Node's C++ does.
// (Node's test-child-process-spawnsync-non-string-args.js, test-child-process-execFile-promisified-abortController.js.)
const { spawnSync, execFile } = require('child_process');

let calls = 0;
const stateful = { toString: () => { calls++; return 'console.log(process.argv.slice(1).join(" "))'; } };
const r = spawnSync(process.execPath, ['-e', stateful, 0, true]);
console.log(r.stdout.toString().trim(), calls);

execFile(process.execPath, ['-e', 'console.log(process.argv.slice(1).join(" "))', 1, null], (err, stdout) => {
  console.log(err, stdout.trim());
});
