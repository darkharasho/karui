// package.json `exports`: conditions, subpath patterns, unexported paths; `main` fallback.
console.log(require('dual').branch);
console.log(require('dual/feature/x').feature);
// `$&` in the matched part is not a replacement pattern.
console.log(require('dual/feature/$&').feature);
console.log(require('dual/package.json').name);
console.log(require('cond'));
// Node 24 matches `module-sync` for require() and import alike.
console.log(require('syncpkg').kind);
console.log(require('plain').main);
try {
  require('dual/private.js');
} catch (err) {
  console.log(err.code);
}
import('dual')
  .then((ns) => {
    console.log(ns.branch);
    return import('dual/feature/x');
  })
  .then((ns) => {
    console.log(ns.feature);
    return import('syncpkg');
  })
  .then((ns) => console.log(ns.kind));
