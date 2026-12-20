// exit: 1
// stderr-contains: { a: 1, b: [ 1, 2 ], c: <ref *1> { self: [Circular *1] } }
const c = {};
c.self = c;
console.log('before');
throw { a: 1, b: [1, 2], c };
