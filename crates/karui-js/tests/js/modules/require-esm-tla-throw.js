// rustron-only
// exit: 1
// stderr-contains: Error: thrown after the await
// Rustron-only: SpiderMonkey has no public way to find top-level await before evaluating, so
// require() runs the module up to its first await before throwing ERR_REQUIRE_ASYNC_MODULE, and
// the rest runs later (Node refuses the module without running it). An error the rest throws
// must still be reported, as an unhandled rejection.
try {
  require('./fixtures/esm/tla-throw.mjs');
} catch (err) {
  console.log(err.code);
}
console.log('after require');
