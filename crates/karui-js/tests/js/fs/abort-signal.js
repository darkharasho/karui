'use strict';
// A signal aborted while writeFile, appendFile or readFile runs rejects the call with an
// AbortError. (Node's test-fs-promises-writefile.js and test-fs-promises-appendfile.js.)
const fs = require('fs');
const path = require('path');
const { makeTmp } = require('./_tmp');

const dir = makeTmp('abort');
const file = path.join(dir, 'a.txt');

async function attempt(name, fn) {
  const controller = new AbortController();
  process.nextTick(() => controller.abort());
  try {
    await fn(controller.signal);
    console.log(name, 'resolved');
  } catch (e) {
    console.log(name, e.name, e.code);
  }
}

(async () => {
  const data = Buffer.from('012'.repeat(2 ** 14));
  await attempt('writeFile', (signal) => fs.promises.writeFile(file, data, { signal }));
  await attempt('appendFile', (signal) => fs.promises.appendFile(file, data, { signal }));
  await attempt('readFile', (signal) => fs.promises.readFile(file, { signal }));
  const handle = await fs.promises.open(file, 'a');
  await attempt('handle.writeFile', (signal) => handle.writeFile(data, { signal }));
  await handle.close();
  console.log('already aborted:');
  try {
    await fs.promises.writeFile(file, 'x', { signal: AbortSignal.abort() });
  } catch (e) {
    console.log(e.name);
  }
})();
