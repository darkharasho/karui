'use strict';

// The global console, as Node's: `log`, `info`, `debug` and `dir` write to `process.stdout`, and
// `error`, `warn` and `trace` to `process.stderr`, through the stream's `write` at call time (so
// code that replaces `process.stdout.write` captures console output). Arguments are formatted
// with util.formatWithOptions (internal/util/inspect.js). Errors thrown by `write` are ignored,
// as Node's global console does.
//
// `table` prints like `log` (Node draws a table).
//
// Exports `{ console }`; the bootstrap makes it the global.

const { formatWithOptions, inspect } = require('internal/util/inspect');
const { performance } = require('internal/web/performance');

let proc;
function stream(name) {
  proc ??= require('internal/process').process;
  return proc[name];
}

const kGroupIndentationWidth = 2;
let groupIndent = '';

function write(name, string) {
  if (groupIndent.length !== 0) {
    if (string.includes('\n')) string = string.replace(/\n/g, `\n${groupIndent}`);
    string = groupIndent + string;
  }
  string += '\n';
  try {
    stream(name).write(string);
  } catch (err) {
    // Node ignores write errors here, except a stack overflow.
    if (err !== null && typeof err === 'object' && err.name === 'InternalError') throw err;
  }
}

function writer(name) {
  return function (...args) {
    write(name, formatWithOptions({}, ...args));
  };
}

function warn(message) {
  stream('emitWarning');
  proc.emitWarning(message);
}

const counts = new Map();
const timers = new Map();

// Node's formatTime (lib/internal/console/constructor.js, v24.22.3; MIT, see js/LICENSES-node.md).
function formatTime(ms) {
  let hours = 0;
  let minutes = 0;
  let seconds = 0;
  if (ms >= 1000) {
    if (ms >= 60000) {
      if (ms >= 3600000) {
        hours = Math.floor(ms / 3600000);
        ms %= 3600000;
      }
      minutes = Math.floor(ms / 60000);
      ms %= 60000;
    }
    seconds = ms / 1000;
  }
  if (hours !== 0 || minutes !== 0) {
    const [secs, millis] = seconds.toFixed(3).split('.');
    const pad = (value) => String(value).padStart(2, '0');
    const res = hours !== 0 ? `${hours}:${pad(minutes)}` : minutes;
    return `${res}:${pad(secs)}.${millis} (${hours !== 0 ? 'h:m' : ''}m:ss.mmm)`;
  }
  if (seconds !== 0) return `${seconds.toFixed(3)}s`;
  return `${Number(ms.toFixed(3))}ms`;
}

function timeLogImpl(name, label, data) {
  const start = timers.get(label);
  if (start === undefined) {
    warn(`No such label '${label}' for console.${name}()`);
    return false;
  }
  const duration = formatTime(performance.now() - start);
  if (data === undefined) console.log('%s: %s', label, duration);
  else console.log('%s: %s', label, duration, ...data);
  return true;
}

// `Trace: message` and the caller's frames, as V8 prints them.
function traceText(message) {
  // Leave out traceText's own frame.
  const frames = require('internal/errors').stackFrames(new Error().stack || '').slice(1);
  return [message ? `Trace: ${message}` : 'Trace', ...frames].join('\n');
}

const console = {
  log: writer('stdout'),
  info: writer('stdout'),
  debug: writer('stdout'),
  error: writer('stderr'),
  warn: writer('stderr'),
  dir(object, options) {
    write('stdout', inspect(object, { customInspect: false, ...options }));
  },
  trace: function trace(...args) {
    write('stderr', traceText(formatWithOptions({}, ...args)));
  },
  assert(expression, ...args) {
    if (!expression) {
      if (args.length && typeof args[0] === 'string') args[0] = `Assertion failed: ${args[0]}`;
      else args.unshift('Assertion failed');
      console.warn(...args);
    }
  },
  count(label = 'default') {
    label = `${label}`;
    const count = (counts.get(label) || 0) + 1;
    counts.set(label, count);
    console.log(`${label}: ${count}`);
  },
  countReset(label = 'default') {
    label = `${label}`;
    if (!counts.has(label)) {
      warn(`Count for '${label}' does not exist`);
      return;
    }
    counts.delete(label);
  },
  group(...data) {
    if (data.length > 0) console.log(...data);
    groupIndent += ' '.repeat(kGroupIndentationWidth);
  },
  groupEnd() {
    groupIndent = groupIndent.slice(0, groupIndent.length - kGroupIndentationWidth);
  },
  time(label = 'default') {
    label = `${label}`;
    if (timers.has(label)) {
      warn(`Label '${label}' already exists for console.time()`);
      return;
    }
    timers.set(label, performance.now());
  },
  timeEnd(label = 'default') {
    label = `${label}`;
    if (timeLogImpl('timeEnd', label)) timers.delete(label);
  },
  timeLog(label = 'default', ...data) {
    timeLogImpl('timeLog', `${label}`, data);
  },
};
console.dirxml = console.log;
console.groupCollapsed = console.group;
console.table = console.log;

module.exports = { console };
