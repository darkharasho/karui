// Node's rules for encoding arguments: Buffer.from treats a non-string or empty encoding as UTF-8,
// toString only undefined, and an unknown one is ERR_UNKNOWN_ENCODING everywhere.
const show = (f) => { try { const r = f(); console.log(Buffer.isBuffer(r) ? [...r].join(',') : JSON.stringify(r)); } catch (e) { console.log(e.name, e.code, e.message); } };
show(() => Buffer.from('abc', 5));
show(() => Buffer.from('abc', ''));
show(() => Buffer.from('abc', null));
show(() => Buffer.from('abc', {}));
show(() => Buffer.from('abc', 'nope'));
show(() => Buffer.from('abc').toString(null));
show(() => Buffer.from('abc').toString(undefined));
show(() => Buffer.from('abc').toString(''));
show(() => Buffer.from('abc').toString(5));
show(() => Buffer.from('abc').toString('UTF8'));
show(() => Buffer.alloc(2, 'ab', 'nope'));
show(() => Buffer.alloc(4, 'ab', 'latin1'));
show(() => Buffer.alloc(4, '6162', 'hex'));
show(() => Buffer.alloc(3).fill('a', 'nope'));
show(() => Buffer.alloc(3).fill('a', 0, 'nope'));
show(() => Buffer.alloc(3).fill('a', 0, 2, 'nope'));
show(() => Buffer.alloc(4).fill('ā', 'latin1'));
show(() => Buffer.alloc(3).write('a', 0, 1, 'nope'));
show(() => Buffer.alloc(3).write('a', null));
show(() => Buffer.byteLength('abc', 'nope'));
