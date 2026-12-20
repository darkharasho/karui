'use strict';

// What node:net shares with node:http: the hooks by which an http.Server (a net.Server whose
// connections live in src/ops/http.rs) swaps in its own ops.
//
//   kListen(options)       -> { rid, address }; throws the op error
//   kStart()               -> starts taking connections (requests) from this[kRid]
//   kRefHandle(rid, refed)
//   kCloseHandle(rid)
//
// callable(Class) lets a class be called without `new`, as Node's function-style Socket and
// Server can: calling it constructs. Subclassing and instanceof see the class itself.

function callable(Class) {
  return new Proxy(Class, {
    apply(target, thisArg, args) {
      return new target(...args);
    },
  });
}

module.exports = {
  callable,
  kRid: Symbol('kRid'),
  kListen: Symbol('kListen'),
  kStart: Symbol('kStart'),
  kRefHandle: Symbol('kRefHandle'),
  kCloseHandle: Symbol('kCloseHandle'),
};
