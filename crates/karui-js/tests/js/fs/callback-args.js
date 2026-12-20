'use strict';
// A callback for a call with no result gets only the error argument (null), as in Node; one with
// a result gets two. (Node's test-fs-close.js.)
const fs = require('fs');
const path = require('path');
const { makeTmp } = require('./_tmp');

const dir = makeTmp('cbargs');
const file = path.join(dir, 'a.txt');
const steps = [
  (next) => fs.writeFile(file, 'x', next('writeFile')),
  (next) => fs.appendFile(file, 'y', next('appendFile')),
  (next) => fs.open(file, 'r', (err, fd) => fs.close(fd, next('close'))),
  (next) => fs.mkdir(path.join(dir, 'd'), next('mkdir')),
  (next) => fs.mkdir(path.join(dir, 'd', 'e'), { recursive: true }, next('mkdir recursive')),
  (next) => fs.mkdir(path.join(dir, 'd', 'e'), { recursive: true }, next('mkdir recursive, exists')),
  (next) => fs.rename(file, path.join(dir, 'b.txt'), next('rename')),
  (next) => fs.readFile(path.join(dir, 'b.txt'), 'utf8', next('readFile')),
  (next) => fs.access(dir, next('access')),
  (next) => fs.unlink(path.join(dir, 'b.txt'), next('unlink')),
  (next) => fs.rm(path.join(dir, 'd'), { recursive: true }, next('rm')),
];
function run(i) {
  if (i === steps.length) return;
  steps[i]((name) => (...args) => {
    console.log(name, args.length, args[0], typeof args[1]);
    run(i + 1);
  });
}
run(0);
