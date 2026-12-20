// Prepended by the harness to the page script and to the preload: `describe(value)` prints a value
// with its types, so a case can see what survived IPC or a context bridge.
function describe(v, seen = []) {
  if (v === undefined) return 'undefined';
  if (v === null) return 'null';
  if (typeof v === 'bigint') return `${v}n`;
  if (typeof v === 'number') return Object.is(v, -0) ? '-0' : String(v);
  if (typeof v === 'string') return JSON.stringify(v);
  if (typeof v === 'boolean') return String(v);
  if (typeof v === 'function') return 'function';
  if (typeof v === 'symbol') return 'symbol';
  if (seen.includes(v)) return '[cycle]';
  const next = [...seen, v];
  if (v instanceof Date) return `Date(${v.getTime()})`;
  if (v instanceof RegExp) return `RegExp(${v})`;
  if (v instanceof Error) return `${v.name}(${v.message})`;
  if (v instanceof Map) return `Map{${[...v].map(([k, x]) => `${describe(k, next)}=>${describe(x, next)}`).join(',')}}`;
  if (v instanceof Set) return `Set{${[...v].map((x) => describe(x, next)).join(',')}}`;
  if (v instanceof ArrayBuffer) return `ArrayBuffer[${[...new Uint8Array(v)].join(',')}]`;
  if (ArrayBuffer.isView(v)) return `${Object.getPrototypeOf(Object.getPrototypeOf(v))[Symbol.toStringTag] === undefined ? v.constructor.name : v[Symbol.toStringTag]}[${[...new Uint8Array(v.buffer, v.byteOffset, v.byteLength)].join(',')}]`;
  if (Array.isArray(v)) return `[${v.map((x) => describe(x, next)).join(',')}]`;
  return `{${Object.keys(v).sort().map((k) => `${k}:${describe(v[k], next)}`).join(',')}}`;
}

if (typeof module !== 'undefined') module.exports = describe;
