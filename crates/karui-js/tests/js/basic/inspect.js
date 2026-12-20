console.log([], {}, [[]], [{}], 'top-level string');
console.log(['it\'s', "a\nb", 'q"uote'], { 'key-with-dash': 1, valid_id: 2, 3: 'num' });
console.log({ a: { b: { c: 1 } }, list: [1, [2, [3]]] });
console.log(-0, [-0], 0.5, 1e21, NaN, -Infinity, 10n, [10n]);
console.log([undefined, null, true], { u: undefined, n: null });
console.log();
console.log('');
console.log([1, 2, 3].map(String));
