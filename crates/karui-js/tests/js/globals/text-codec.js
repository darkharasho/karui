console.log(JSON.stringify(new TextDecoder().decode(new Uint8Array([0xff, 0x61]))));
try {
  new TextDecoder('utf-8', { fatal: true }).decode(new Uint8Array([0xff]));
  console.log('no throw');
} catch (err) {
  console.log(err instanceof TypeError, err.code);
}
console.log([...new TextEncoder().encode('\ud800')].join(','));
console.log([...Buffer.from('\ud800')].join(','));

const decoder = new TextDecoder();
console.log(decoder.encoding, decoder.fatal, decoder.ignoreBOM);
console.log(new TextDecoder().decode(new Uint8Array([0xef, 0xbb, 0xbf, 0x68, 0x69])));
console.log(new TextDecoder('utf-8', { ignoreBOM: true }).decode(new Uint8Array([0xef, 0xbb, 0xbf, 0x68])).length);
console.log(new TextDecoder().decode(), new TextDecoder().decode(new ArrayBuffer(0)) === '');
console.log(new TextDecoder().decode(new Uint8Array([0x68, 0xc3, 0xa9]).buffer));
console.log(new TextDecoder().decode(new DataView(new Uint8Array([0x61, 0x62, 0x63]).buffer, 1)));

// Streaming: a multi-byte character split across chunks.
const euro = new TextEncoder().encode('€');
const streaming = new TextDecoder();
console.log(JSON.stringify(streaming.decode(euro.subarray(0, 1), { stream: true}) + streaming.decode(euro.subarray(1), { stream: true }) + streaming.decode()));

const utf16 = new TextDecoder('utf-16le');
console.log(utf16.encoding, utf16.decode(new Uint8Array([0x68, 0x00, 0xac, 0x20])));
try {
  new TextDecoder('nope');
} catch (err) {
  console.log(err.name, err.code);
}

const into = new Uint8Array(4);
console.log(JSON.stringify(new TextEncoder().encodeInto('a€b', into)), [...into].join(','));
console.log(new TextEncoder().encoding, new TextEncoder().encode().length);

console.log(btoa('hello'), atob('aGVsbG8='), atob(' aGVs bG8 '));
try {
  btoa('€');
} catch (err) {
  console.log(err.name, err instanceof DOMException);
}
try {
  atob('a');
} catch (err) {
  console.log(err.name);
}

// A detached buffer decodes as empty, as in Node.
const detached = new Uint8Array([0x61]);
structuredClone(detached.buffer, { transfer: [detached.buffer] });
console.log(JSON.stringify(new TextDecoder().decode(detached)), JSON.stringify(new TextDecoder().decode(detached.buffer)));

// Only UTF-8 replaces lone surrogates; the other encodings keep their code units, as in Node.
const lone = 'a𐀀\udfffb';
for (const encoding of ['utf8', 'utf16le', 'ucs2', 'latin1', 'binary', 'ascii']) {
  const bytes = Buffer.from(lone, encoding);
  const written = Buffer.alloc(12);
  const n = written.write(lone, 1, encoding);
  console.log(encoding, [...bytes].join(','), n, [...written.subarray(0, n + 1)].join(','), Buffer.byteLength(lone, encoding));
}
console.log(JSON.stringify(Buffer.from('\ud800', 'utf16le').toString('utf16le')) === JSON.stringify('\ud800'));
