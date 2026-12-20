// Errors for modules that cannot be found.
function attempt(spec) {
  try {
    require(spec);
    console.log('found', spec);
  } catch (err) {
    console.log(err.code, err.message.split('\n')[0]);
  }
}
attempt('./nope');
attempt('no-such-package');
attempt('node:nope');
attempt('./fixtures/cjs');
try {
  require('./nope');
} catch (err) {
  console.log(err.requireStack.length, err.requireStack[0] === __filename);
}
import('./nope.mjs').catch((err) => {
  console.log(err.code, err.message.startsWith("Cannot find module '"), err.message.endsWith(' imported from ' + __filename));
});
