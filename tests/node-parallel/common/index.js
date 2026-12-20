// Rustron's small stand-in for Node's test/common (Node v24.22.3), covering only what the listed
// tests use. Helper semantics follow Node's test/common/index.js.
//
// Any other helper is missing on purpose: reading it throws an error naming the helper, and the
// test that needed it is excluded (`common: <helper>` in excluded.txt) rather than shimmed.
'use strict';

const assert = require('assert');
const { inspect } = require('util');

const isWindows = process.platform === 'win32';
const isLinux = process.platform === 'linux';

const noop = () => {};

const mustCallChecks = [];

function runCallChecks(exitCode) {
  if (exitCode !== 0) return;

  const failed = mustCallChecks.filter((context) => {
    if ('minimum' in context) {
      context.messageSegment = `at least ${context.minimum}`;
      return context.actual < context.minimum;
    }
    context.messageSegment = `exactly ${context.exact}`;
    return context.actual !== context.exact;
  });

  for (const context of failed) {
    console.log('Mismatched %s function calls. Expected %s, actual %d.',
                context.name, context.messageSegment, context.actual);
    console.log(context.stack.split('\n').slice(2).join('\n'));
  }

  if (failed.length) process.exit(1);
}

function mustCallInner(fn, criteria = 1, field) {
  if (typeof fn === 'number') {
    criteria = fn;
    fn = noop;
  } else if (fn === undefined) {
    fn = noop;
  }

  if (typeof criteria !== 'number')
    throw new TypeError(`Invalid ${field} value: ${criteria}`);

  const context = {
    [field]: criteria,
    actual: 0,
    stack: String(new Error().stack),
    name: fn.name || '<anonymous>',
  };

  // One exit listener for all checks.
  if (mustCallChecks.length === 0) process.on('exit', runCallChecks);
  mustCallChecks.push(context);

  const wrapped = function() {
    context.actual++;
    return fn.apply(this, arguments);
  };
  Object.defineProperties(wrapped, {
    name: { value: fn.name, writable: false, enumerable: false, configurable: true },
    length: { value: fn.length, writable: false, enumerable: false, configurable: true },
  });
  return wrapped;
}

function mustCall(fn, exact) {
  return mustCallInner(fn, exact, 'exact');
}

function mustCallAtLeast(fn, minimum) {
  return mustCallInner(fn, minimum, 'minimum');
}

function mustSucceed(fn, exact) {
  return mustCall(function(err, ...args) {
    assert.ifError(err);
    if (typeof fn === 'function')
      return fn.apply(this, args);
  }, exact);
}

function mustNotCall(msg) {
  return function mustNotCall(...args) {
    const argsInfo = args.length > 0 ?
      `\ncalled with arguments: ${args.map((arg) => inspect(arg)).join(', ')}` : '';
    assert.fail(`${msg || 'function should not have been called'}${argsInfo}`);
  };
}

function expectsError(validator, exact) {
  return mustCall((...args) => {
    if (args.length !== 1) {
      assert.fail(`Expected one argument, got ${inspect(args)}`);
    }
    const error = args.pop();
    // The error message should be non-enumerable.
    assert.strictEqual(Object.prototype.propertyIsEnumerable.call(error, 'message'), false);
    assert.throws(() => { throw error; }, validator);
    return true;
  }, exact);
}

const helpers = {
  mustCall,
  mustCallAtLeast,
  mustNotCall,
  mustSucceed,
  expectsError,
  isWindows,
  isLinux,
};

// Names the module system or inspection may probe on any exports object.
const probes = new Set(['__esModule', 'then', 'default', 'constructor', 'toJSON', 'inspect']);

function strict(obj, prefix) {
  return new Proxy(obj, {
    get(target, key, receiver) {
      if (typeof key === 'symbol' || key in target || probes.has(key))
        return Reflect.get(target, key, receiver);
      throw new Error(`rustron common shim: missing helper ${prefix}${key}`);
    },
  });
}

// tmpdir.js and fixtures.js guard their exports the same way.
helpers[Symbol.for('rustron.common.strict')] = strict;

module.exports = strict(helpers, '');
