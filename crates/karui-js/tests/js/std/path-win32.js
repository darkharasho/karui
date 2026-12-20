const path = require('path');
const { win32 } = path;

// win32.resolve() against a fixed working directory.
process.cwd = () => 'C:\\Users\\me';

console.log(require('node:path/win32') === win32, win32.sep, win32.delimiter);
console.log(win32.join('C:\\a\\..\\b', 'c'), win32.join('\\\\server\\share', 'x', '..', 'y'), win32.join('a\\', 'b\\'));
console.log(win32.normalize('C:\\a\\..\\b'), win32.normalize('\\\\server\\share\\x\\'), win32.normalize('C:'), win32.normalize('c:/x//y/'));
console.log(win32.resolve('D:\\x', 'y'), win32.resolve('\\\\server\\share\\x', '..\\z'), win32.resolve('C:\\a', 'D:\\b', 'c'));
console.log(win32.relative('C:\\a\\b', 'C:\\a\\c'), win32.relative('C:\\a', 'D:\\b'), win32.relative('\\\\server\\share\\x', '\\\\server\\share\\y\\z'));
console.log(win32.parse('C:\\path\\dir\\file.txt'));
console.log(win32.parse('\\\\server\\share\\x\\'), win32.parse('C:'));
console.log(win32.format({ root: 'C:\\', dir: 'C:\\path', base: 'f.txt' }));
console.log(win32.isAbsolute('C:\\a'), win32.isAbsolute('C:a'), win32.isAbsolute('\\\\server\\share'), win32.isAbsolute('/x'), win32.isAbsolute('a'));
console.log(win32.toNamespacedPath('C:\\a\\b'), win32.toNamespacedPath('\\\\server\\share\\x'), win32.toNamespacedPath('rel'));
console.log(win32.dirname('C:\\a\\b\\'), win32.basename('C:\\a\\b.txt', '.txt'), win32.extname('C:\\a\\b.TXT'), win32.dirname('\\\\server\\share\\x'));
