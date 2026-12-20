const url = require('url');
const { fileURLToPath, pathToFileURL } = url;

console.log(url.URL === URL, url.URLSearchParams === URLSearchParams);

// Paths for this platform; both branches print the same lines.
const windows = process.platform === 'win32';
const samples = windows
  ? ['C:\\dir\\with space\\a%b#c.txt', 'C:\\x\\?.txt']
  : ['/dir/with space/a%b#c.txt', '/x/?.txt'];
for (const p of samples) {
  const u = pathToFileURL(p);
  const back = fileURLToPath(u);
  console.log(u.pathname.replace(/^\/C:/, ''), back === p, fileURLToPath(u.href) === p);
}

// A drive path through the explicit Windows option works on every platform.
const w = pathToFileURL('C:\\Program Files\\a#1.txt', { windows: true });
console.log(w.href, fileURLToPath(w, { windows: true }));
// Characters Node escapes beyond the URL path set.
console.log(pathToFileURL('/a[b]^|~', { windows: false }).href, pathToFileURL('C:\\a[b]^|~', { windows: true }).href);
console.log(fileURLToPath(pathToFileURL('/a[b]^|~', { windows: false }), { windows: false }));
console.log(fileURLToPath('file:///C:/a%20b/c', { windows: true }), fileURLToPath('file://server/share/x', { windows: true }));
console.log(fileURLToPath('file:///tmp/a%20b', { windows: false }));

for (const bad of ['http://x/y', 'file:///a%2fb']) {
  try {
    fileURLToPath(bad, { windows: false });
  } catch (err) {
    console.log(err.code);
  }
}

console.log(url.format({ protocol: 'https', hostname: 'example.com', pathname: '/a b', query: { x: '1', y: ['2', '3'] } }));
console.log(url.format(new URL('https://user:pw@example.com/p?q#h'), { auth: false, fragment: false, search: false }));
const parsed = url.parse('http://user:pass@host.com:8080/p/a/t/h?query=string#hash', true);
console.log(parsed.protocol, parsed.auth, parsed.host, parsed.port, parsed.hostname, parsed.hash, parsed.search, parsed.pathname, parsed.path, parsed.href);
console.log(parsed.query);
console.log(url.parse('/relative?x=1').pathname, url.parse('//h/p', false, true).host);
console.log(url.resolve('http://a/b/c', '../d'), url.resolve('/one/two', 'three'));

// format(URL, { unicode }) decodes a punycode host.
const idn = new URL('http://user:pw@xn--lxadjcdq3a.com/a?q#h');
console.log(url.format(idn, { unicode: true }), url.format(idn, { unicode: true, auth: false, search: false, fragment: false }), url.format(idn));

// fileURLToPath takes URL-like objects (Node's duck typing), but not legacy Url objects.
console.log(fileURLToPath({ href: 'file:///tmp/a%20b', protocol: 'file:', hostname: '', pathname: '/tmp/a%20b' }, { windows: false }));
try {
  fileURLToPath(url.parse('file:///x'));
} catch (err) {
  console.log(err.code);
}
