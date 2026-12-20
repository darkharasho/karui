'use strict';

// `performance.now()` and `performance.timeOrigin`: milliseconds since the process started
// (monotonic), and the wall-clock time it started (ms since the epoch).

const { ops } = internal;

const timeOrigin = ops.processInfo().timeOrigin;

function now() {
  return Number(ops.processHrtime()) / 1e6;
}

class Performance {
  get timeOrigin() {
    return timeOrigin;
  }

  now() {
    return now();
  }

  toJSON() {
    return { timeOrigin };
  }

  get [Symbol.toStringTag]() {
    return 'Performance';
  }
}

const performance = new Performance();

module.exports = { performance, Performance, now };
