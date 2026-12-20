'use strict';
// err.stack has V8's form, `Name: message` then `    at fn (file:line:col)` frames, as Node's;
// util.format and util.inspect of an error print its stack. (Node's test-util-format.js.)
const util = require('util');

function where(stack) {
  // The frames' file paths differ between machines; keep their shape.
  return stack.split('\n').slice(0, 2).map((l) => l.replace(/\(.*[\\/]/, '(<dir>/').replace(/^( +at )\/.*[\\/]/, '$1<dir>/'));
}
function make() {
  return new Error('foo');
}
const err = make();
console.log(where(err.stack));
console.log(util.format(err) === err.stack, util.inspect(err) === err.stack);

class CustomError extends Error {
  constructor(msg) {
    super();
    Object.defineProperty(this, 'message', { value: msg, enumerable: false });
    Object.defineProperty(this, 'name', { value: 'CustomError', enumerable: false });
    Error.captureStackTrace(this, CustomError);
  }
}
const custom = new CustomError('bar');
console.log(custom.stack.split('\n')[0], util.format(custom) === custom.stack);

try {
  null.x;
} catch (e) {
  console.log(e.stack.split('\n')[0].startsWith('TypeError: '), /^ {4}at /.test(e.stack.split('\n')[1]));
}
try {
  require('fs').readFileSync(123.5);
} catch (e) {
  console.log(e.stack.split('\n')[0]);
}
const plain = {};
Error.captureStackTrace(plain);
console.log(plain.stack.split('\n')[0], /^ {4}at /.test(plain.stack.split('\n')[1]));
