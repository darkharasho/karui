// Copyright Joyent, Inc. and other Node contributors.
//
// Permission is hereby granted, free of charge, to any person obtaining a
// copy of this software and associated documentation files (the
// "Software"), to deal in the Software without restriction, including
// without limitation the rights to use, copy, modify, merge, publish,
// distribute, sublicense, and/or sell copies of the Software, and to permit
// persons to whom the Software is furnished to do so, subject to the
// following conditions:
//
// The above copyright notice and this permission notice shall be included
// in all copies or substantial portions of the Software.
//
// THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS
// OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF
// MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN
// NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM,
// DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR
// OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE
// USE OR OTHER DEALINGS IN THE SOFTWARE.


'use strict';

// node:os, on the ops in src/ops/os.rs. tmpdir() is Node v24.22.3's (lib/os.js); the rest asks
// the OS as libuv does. Not here yet: availableParallelism, endianness, loadavg, uptime,
// networkInterfaces, getPriority/setPriority, version, machine, constants and devNull.

const { ops } = internal;
const { fromOpError } = require('internal/errors');

const isWindows = process.platform === 'win32';

function call(name) {
  try {
    return ops[name]();
  } catch (raw) {
    throw fromOpError(raw);
  }
}

function homedir() {
  return call('osHomedir');
}

function tmpdir() {
  if (isWindows) {
    const env = process.env;
    let path = env.TEMP || env.TMP || `${env.SystemRoot || env.windir}\\temp`;
    // A trailing backslash goes, except after a drive letter (`C:\`).
    if (path.length > 1 && path.endsWith('\\') && !path.endsWith(':\\')) path = path.slice(0, -1);
    return path;
  }
  const path = process.env.TMPDIR || process.env.TMP || process.env.TEMP || '/tmp';
  return path.length > 1 && path.endsWith('/') ? path.slice(0, -1) : path;
}

function hostname() {
  return call('osHostname');
}

function platform() {
  return process.platform;
}

function type() {
  return call('osUname')[0];
}

function release() {
  return call('osUname')[1];
}

function arch() {
  return process.arch;
}

function cpus() {
  return call('osCpus').map(([model, speed, user, nice, sys, idle, irq]) => ({
    model,
    speed,
    times: { user, nice, sys, idle, irq },
  }));
}

function totalmem() {
  return call('osMemory')[0];
}

function freemem() {
  return call('osMemory')[1];
}

function userInfo(options) {
  const info = call('osUserInfo');
  const user = Object.create(null);
  Object.assign(user, info);
  if (options?.encoding === 'buffer') {
    const { Buffer } = require('buffer');
    for (const key of ['username', 'homedir', 'shell']) {
      if (typeof user[key] === 'string') user[key] = Buffer.from(user[key]);
    }
  }
  return user;
}

// Node's functions report their value when converted to a primitive.
for (const fn of [arch, freemem, homedir, hostname, platform, release, tmpdir, totalmem, type]) {
  fn[Symbol.toPrimitive] = () => fn();
}

module.exports = {
  arch,
  cpus,
  freemem,
  homedir,
  hostname,
  platform,
  release,
  tmpdir,
  totalmem,
  type,
  userInfo,
};

Object.defineProperty(module.exports, 'EOL', { value: isWindows ? '\r\n' : '\n', enumerable: true, configurable: true });
