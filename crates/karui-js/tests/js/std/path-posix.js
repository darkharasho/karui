const path = require('path');
const { posix } = path;

// resolve() against a fixed working directory.
process.cwd = () => '/home/user/project';

console.log(require('node:path/posix') === posix, posix.posix === posix, posix.win32 === path.win32);
console.log(posix.sep, posix.delimiter);
console.log(posix.join('/a', 'b', '../c', './d'), posix.join(''), posix.join('a/', 'b/'), posix.join('/', '..', 'x'));
console.log(posix.resolve('a', 'b'), posix.resolve('/x', 'y', '..', 'z/'), posix.resolve(), posix.resolve('/a/b', '../../..'));
console.log(posix.relative('/data/a/b', '/data/c/d'), JSON.stringify(posix.relative('/a', '/a')), posix.relative('/a/b', '/a/b/c/d'), posix.relative('/', '/x'));
console.log(posix.parse('/home/user/file.tar.gz'));
console.log(posix.parse('./.bashrc'), posix.parse('/'), posix.parse('dir/'));
console.log(posix.format({ root: '/', dir: '/home', base: 'f.txt' }), posix.format({ name: 'n', ext: 'e' }), posix.format({ root: '/', name: 'x', ext: '.y' }));
console.log(posix.normalize('/a//b/../c/./d/'), posix.normalize(''), posix.normalize('a/../..'), posix.normalize('//x'));
console.log(posix.isAbsolute('/a'), posix.isAbsolute('a'), posix.isAbsolute(''));
console.log(posix.toNamespacedPath('/a/b'), posix.dirname('/a/b/'), posix.dirname('a'), posix.basename('/a/b.js', '.js'), posix.basename('/a/b/'), posix.extname('x.tar.gz'), JSON.stringify(posix.extname('.rc')));
try {
  posix.join('a', 1);
} catch (err) {
  console.log(err.name, err.code, err.message);
}
