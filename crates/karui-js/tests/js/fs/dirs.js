'use strict';

// mkdir (recursive), mkdtemp, readdir (withFileTypes, recursive), rmdir, rm and cp.

const fs = require('fs');
const fsp = require('fs/promises');
const path = require('path');
const { makeTmp, scrub } = require('./_tmp');

const dir = makeTmp('dirs');
const p = (...parts) => path.join(dir, ...parts);
const show = (value) => scrub(value, dir);
// mkdir's recursive result: on Windows Node returns the first directory made as a namespaced
// path (\\?\C:\...), so check the raw value against that and show it without the prefix.
const first = (value, expected) => {
  const want = process.platform === 'win32' ? path.toNamespacedPath(expected) : expected;
  return `${value === want} ${show(value.replace(/^\\\\\?\\/, ''))}`;
};

console.log('mkdir recursive:', first(fs.mkdirSync(p('a', 'b', 'c'), { recursive: true }), p('a')));
console.log('mkdir recursive again:', fs.mkdirSync(p('a', 'b', 'c'), { recursive: true }));
console.log('mkdir plain:', fs.mkdirSync(p('a', 'd')));
fs.writeFileSync(p('a', 'z.txt'), 'z');
fs.writeFileSync(p('a', 'b', 'y.txt'), 'y');
fs.writeFileSync(p('a', 'b', 'c', 'x.txt'), 'x');

const dirents = fs.readdirSync(p('a'), { withFileTypes: true });
console.log('withFileTypes:', dirents.map((d) => `${d.name}:${d.isDirectory()}:${d.isFile()}`).sort().join(' '));
console.log('dirent:', dirents[0] instanceof fs.Dirent, show(dirents[0].parentPath));
console.log('names:', fs.readdirSync(p('a')).sort().join(' '));
console.log('recursive:', fs.readdirSync(p('a'), { recursive: true }).map(show).sort().join(' '));
console.log(
  'recursive dirents:',
  fs.readdirSync(p('a'), { recursive: true, withFileTypes: true }).map((d) => show(path.join(d.parentPath, d.name))).sort().join(' '),
);

const temp = fs.mkdtempSync(p('tmp-'));
console.log('mkdtemp:', /^tmp-[A-Za-z0-9]{6}$/.test(path.basename(temp)), fs.statSync(temp).isDirectory());
fs.rmdirSync(temp);
console.log('rmdir:', fs.existsSync(temp));

fs.rmSync(p('missing'), { recursive: true, force: true });
console.log('rm missing with force: ok');
try {
  fs.rmSync(p('a', 'b'));
} catch (err) {
  console.log('rm dir without recursive:', err.code, err.name);
}

fs.cpSync(p('a'), p('copy'), { recursive: true });
console.log('cpSync:', fs.readdirSync(p('copy'), { recursive: true }).map(show).sort().join(' '));
console.log('cpSync content:', fs.readFileSync(p('copy', 'b', 'c', 'x.txt'), 'utf8'));
fs.cpSync(p('a'), p('filtered'), { recursive: true, filter: (src) => !src.endsWith('y.txt') });
console.log('cpSync filter:', fs.readdirSync(p('filtered'), { recursive: true }).map(show).sort().join(' '));

fs.rmSync(p('copy'), { recursive: true });
console.log('rm recursive:', fs.existsSync(p('copy')));

fs.readdir(p('a'), (err, names) => {
  console.log('cb readdir:', err, names.sort().join(' '));
  fs.mkdir(p('cb', 'deep'), { recursive: true }, (err, made) => {
    console.log('cb mkdir:', err, first(made, p('cb')));
    fs.cp(p('a'), p('cb', 'copy'), { recursive: true }, (err) => {
      console.log('cb cp:', err, fs.readdirSync(p('cb', 'copy')).sort().join(' '));
      fs.rm(p('cb'), { recursive: true }, (err) => {
        console.log('cb rm:', err, fs.existsSync(p('cb')));
        promises();
      });
    });
  });
});

async function promises() {
  console.log('promise mkdir:', first(await fsp.mkdir(p('pr', 'deep'), { recursive: true }), p('pr')));
  const entries = await fsp.readdir(p('a'), { withFileTypes: true });
  console.log('promise readdir:', entries.map((d) => `${d.name}:${d.isDirectory()}`).sort().join(' '));
  await fsp.cp(p('a'), p('pr', 'copy'), { recursive: true, filter: async (src) => !src.endsWith('z.txt') });
  console.log('promise cp:', (await fsp.readdir(p('pr', 'copy'), { recursive: true })).map(show).sort().join(' '));
  console.log('promise rm:', await fsp.rm(p('pr'), { recursive: true }), fs.existsSync(p('pr')));
  console.log('promise rm missing:', await fsp.rm(p('pr'), { force: true }));
  const temp = await fsp.mkdtemp(p('ptmp-'));
  console.log('promise mkdtemp:', path.basename(temp).length, await fsp.rmdir(temp));
}
