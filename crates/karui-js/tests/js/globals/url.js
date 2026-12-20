const u = new URL('../a?b=1#c', 'file:///x/y/z');
for (const key of ['href', 'origin', 'protocol', 'username', 'password', 'host', 'hostname', 'port', 'pathname', 'search', 'hash']) {
  console.log(key, JSON.stringify(u[key]));
}
console.log(u.searchParams.get('b'), String(u), JSON.stringify(u));

const h = new URL('HTTP://User:Pa%20ss@EXAMPLE.com:80/a b/../c?q=a b#f g');
console.log(h.href, h.origin, h.host, h.port, h.username, h.password);
const p = new URL('https://example.com:8443/');
console.log(p.host, p.port, p.origin);
p.pathname = '/new path';
p.search = 'x=1';
p.hash = 'top';
p.port = '443';
console.log(p.href);
p.searchParams.append('y', 'a b&c');
console.log(p.href, p.search);
p.search = '';
console.log(p.searchParams.size, p.href);
console.log(new URL('http://münchen.de/').hostname, new URL('http://[::1]:3000/x').host);

const params = new URLSearchParams('z=1&a=2&a=1&b=%20x+y');
console.log(params.get('a'), params.getAll('a').join('|'), params.has('z'), params.get('b'), params.size);
params.sort();
console.log(params.toString());
for (const [k, v] of params) console.log(k, v);
console.log([...params.keys()].join(','), [...params.values()].join(','));
params.delete('a');
params.set('z', 'é');
params.append('n', 'v');
console.log(params.toString());
console.log(new URLSearchParams({ a: '1', b: 'two' }).toString(), new URLSearchParams([['x', 'y']]).toString());
console.log(new URLSearchParams('?q=1').get('q'));

console.log(URL.canParse('nope'), URL.canParse('/a', 'http://x'), URL.canParse('http://x'));
try {
  new URL('nope');
} catch (err) {
  console.log(err instanceof TypeError, err.code, err.message);
}
