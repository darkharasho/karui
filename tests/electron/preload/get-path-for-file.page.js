const file = { name: 'a.zip', path: '/tmp/mods/a.zip', size: 0, type: '' };
console.log('path:', window.files.pathOf(file));
console.log('no path:', JSON.stringify(window.files.pathOf({ name: 'b.zip' })));
console.log('not a file:', JSON.stringify(window.files.pathOf(null)));
window.files.finish();
