// stderr-contains: warned { w: 1 }
// stderr-contains: Trace: traced
// Console writes go through process.stdout/process.stderr, so replacing write() captures them.
const captured = [];
const original = process.stdout.write;
process.stdout.write = function (chunk) {
  captured.push(String(chunk));
  return true;
};
console.log('log %s', 'formatted', { a: 1 });
console.info('info');
console.debug('debug');
process.stdout.write = original;
console.log(captured);

const errors = [];
const originalErr = process.stderr.write;
process.stderr.write = (chunk) => {
  errors.push(String(chunk));
  return true;
};
console.error('err');
console.warn('warn');
process.stderr.write = originalErr;
console.log(errors);
console.warn('warned', { w: 1 });
console.trace('traced');

// The rest of the console API.
console.group('group');
console.log('indented');
console.group();
console.log({ nested: true });
console.groupEnd();
console.groupEnd();
console.log('back');
console.count();
console.count('x');
console.count();
console.countReset();
console.count();
console.assert(true, 'not shown');
console.dir({ d: { e: { f: { g: 1 } } } }, { depth: 0 });
console.log('%c', 'css');
