const t = performance.now();
console.log(typeof t, t >= 0, performance.timeOrigin > 1.6e12, Math.abs(performance.timeOrigin + t - Date.now()) < 1000);
const values = crypto.getRandomValues(new Uint8Array(16));
console.log(values.length, values instanceof Uint8Array);
const words = new Uint32Array(4);
console.log(crypto.getRandomValues(words) === words);
console.log(/^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/.test(crypto.randomUUID()));
try {
  crypto.getRandomValues(new Float32Array(1));
} catch (err) {
  console.log(err.name);
}
try {
  crypto.getRandomValues(new Uint8Array(65537));
} catch (err) {
  console.log(err.name);
}
for (const name of ['Buffer', 'process', 'URL', 'TextEncoder', 'structuredClone', 'AbortController', 'atob']) {
  const d = Object.getOwnPropertyDescriptor(globalThis, name);
  console.log(name, typeof globalThis[name], d && d.enumerable);
}
const { StringDecoder } = require('string_decoder');
const sd = new StringDecoder('utf8');
const euro = Buffer.from('€');
console.log(JSON.stringify(sd.write(euro.subarray(0, 2)) + '|' + sd.write(euro.subarray(2)) + '|' + sd.end()));
