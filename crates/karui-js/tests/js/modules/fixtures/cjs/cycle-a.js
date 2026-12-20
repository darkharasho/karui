exports.a1 = 'a1';
const b = require('./cycle-b');
exports.a2 = 'a2';
exports.bSawA = b.sawA;
