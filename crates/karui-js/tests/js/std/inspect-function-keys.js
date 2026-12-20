'use strict';
// util.inspect with showHidden lists a function's own keys in V8's order: length, name, then
// prototype and the rest. (Node's test-util-format.js.)
const util = require('util');

function func() {}
func.extra = 1;
console.log(util.inspect(func, { showHidden: true }));
class K {}
console.log(util.inspect(K, { showHidden: true }));
console.log(util.inspect(() => {}, { showHidden: true }));
console.log(util.format('%o', { func }));
