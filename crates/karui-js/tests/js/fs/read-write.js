'use strict';

// writeFile, readFile and appendFile in their sync, callback and promise forms, with the
// utf8, base64 and null (Buffer) encodings.

const fs = require('fs');
const fsp = require('fs/promises');
const path = require('path');
const { makeTmp } = require('./_tmp');

const dir = makeTmp('read-write');
const file = (name) => path.join(dir, name);

console.log('fs.promises is fs/promises:', fs.promises === fsp, fsp === require('node:fs/promises'));

// Sync.
fs.writeFileSync(file('s.txt'), 'héllo');
fs.appendFileSync(file('s.txt'), ' wörld');
console.log('sync utf8:', fs.readFileSync(file('s.txt'), 'utf8'));
console.log('sync base64:', fs.readFileSync(file('s.txt'), { encoding: 'base64' }));
const buf = fs.readFileSync(file('s.txt'));
console.log('sync null:', Buffer.isBuffer(buf), buf.length, fs.readFileSync(file('s.txt'), null).equals(buf));
fs.writeFileSync(file('bytes.bin'), new Uint8Array([0, 1, 254, 255]));
console.log('sync Uint8Array:', fs.readFileSync(file('bytes.bin')));
fs.writeFileSync(file('b64.txt'), 'aGkgdGhlcmU=', 'base64');
console.log('sync written as base64:', fs.readFileSync(file('b64.txt'), 'utf8'));
fs.writeFileSync(file('s.txt'), Buffer.from('replaced'), { flag: 'w' });
fs.writeFileSync(file('s.txt'), '!', { flag: 'a' });
console.log('sync flags:', fs.readFileSync(file('s.txt'), 'utf8'));
fs.writeFileSync(file('empty.txt'), '');
console.log('sync empty:', JSON.stringify(fs.readFileSync(file('empty.txt'), 'utf8')), fs.readFileSync(file('empty.txt')).length);

// Callbacks, then promises.
fs.writeFile(file('c.txt'), 'callback', (err) => {
  console.log('cb write:', err);
  fs.appendFile(file('c.txt'), Buffer.from(' appended'), (err) => {
    console.log('cb append:', err);
    fs.readFile(file('c.txt'), 'utf8', (err, text) => {
      console.log('cb utf8:', err, text);
      fs.readFile(file('c.txt'), { encoding: 'base64' }, (err, text) => {
        console.log('cb base64:', err, text);
        fs.readFile(file('c.txt'), (err, data) => {
          console.log('cb null:', err, Buffer.isBuffer(data), data.toString());
          promises();
        });
      });
    });
  });
});

async function promises() {
  console.log('promise write:', await fsp.writeFile(file('p.txt'), 'promise', { encoding: 'utf8', mode: 0o644 }));
  console.log('promise append:', await fsp.appendFile(file('p.txt'), ' appended'));
  console.log('promise utf8:', await fsp.readFile(file('p.txt'), 'utf8'));
  console.log('promise base64:', await fsp.readFile(file('p.txt'), { encoding: 'base64' }));
  const data = await fsp.readFile(file('p.txt'));
  console.log('promise null:', Buffer.isBuffer(data), data.length);
  await fsp.writeFile(file('p.txt'), new Uint8Array([104, 105]));
  console.log('promise Uint8Array:', await fsp.readFile(file('p.txt'), 'utf8'));
}
