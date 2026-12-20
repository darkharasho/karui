// A built-in wins over a node_modules package of the same name (node_modules/module here).
const mod = require('module');
console.log(mod === require('node:module'), typeof mod.createRequire);
console.log(require.resolve('module'));
import('module').then((ns) => console.log(ns.default === mod));
