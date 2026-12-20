// pathToFileURL of a UNC path: a hostname with a forbidden host code point throws ERR_INVALID_URL;
// a URL delimiter in it ends the hostname. (Node's test-url-pathtofileurl.js.)
const { pathToFileURL } = require('url');

for (const p of ['\\\\exa mple\\share\\f', '\\\\host@name\\share\\f', '\\\\host:name\\share\\f',
                 '\\\\host[name\\share\\f', '\\\\host]name\\share\\f']) {
  try {
    console.log('no throw', pathToFileURL(p, { windows: true }).href);
  } catch (e) {
    console.log(e.name, e.code);
  }
}
for (const p of ['\\\\host#name\\share\\f', '\\\\host?name\\share\\f', '\\\\host/name\\share\\f',
                 '\\\\server\\share\\a b.txt']) {
  console.log(pathToFileURL(p, { windows: true }).href);
}
