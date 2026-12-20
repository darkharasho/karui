'use strict';

// 64 MiB through writeFileSync/readFileSync and the promise forms, unchanged.

const fs = require('fs');
const path = require('path');
const { makeTmp } = require('./_tmp');

const dir = makeTmp('large');
const file = path.join(dir, 'large.bin');
const size = 64 * 1024 * 1024;
const pattern = Buffer.alloc(251);
for (let i = 0; i < pattern.length; i++) pattern[i] = i;
const data = Buffer.alloc(size, pattern);

fs.writeFileSync(file, data);
const back = fs.readFileSync(file);
console.log(back.length === size && back.equals(data));

fs.promises.readFile(file).then(async (again) => {
  console.log(again.length === size && again.equals(data));
  await fs.promises.writeFile(file, again.subarray(1));
  console.log(fs.statSync(file).size === size - 1);
});
