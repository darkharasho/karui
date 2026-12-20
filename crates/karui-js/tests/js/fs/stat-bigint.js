// rustron-only
'use strict';

// `bigint: true` is not supported yet: it throws instead of being ignored.

const fs = require('fs');

const calls = [
  () => fs.statSync('.', { bigint: true }),
  () => fs.lstatSync('.', { bigint: true }),
  () => fs.stat('.', { bigint: true }, () => console.log('called back')),
];
for (const call of calls) {
  try {
    call();
    console.log('no error');
  } catch (err) {
    console.log(err.code, err.message);
  }
}
fs.promises.stat('.', { bigint: true }).catch((err) => console.log('promise:', err.code));
