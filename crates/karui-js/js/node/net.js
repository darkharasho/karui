'use strict';

// node:net for rustron, following Node v24.22.3's behaviour: TCP servers and sockets, and local
// sockets (a Unix socket on POSIX, a named pipe `\\.\pipe\name` on Windows), over the ops of
// src/ops/net.rs. A Socket is a Duplex over an io.rs stream: reads, writes and closes go through
// internal/stream_rid.js, and end() is `ops.ioShutdown`. Not here: socket timeouts, keep-alive
// and no-delay settings (accepted and ignored), autoSelectFamily, BlockList, SocketAddress,
// listening on a handle or fd, and cluster.

const { ops } = internal;
const EventEmitter = require('events');
const { Duplex } = require('stream');
const { codes, errnoException, exceptionWithHostPort } = require('internal/errors');
const { readFromRid, writeToRid, closeRid, reopenRid } = require('internal/stream_rid');
const { callable, kRid, kListen, kStart, kRefHandle, kCloseHandle } = require('internal/net');

const kInfo = Symbol('kInfo');
const kRefed = Symbol('kRefed');
const kAddress = Symbol('kAddress');
const kPendingWrite = Symbol('kPendingWrite');
const kReadWaiting = Symbol('kReadWaiting');
const kAccepted = Symbol('kAccepted');

// A port as Node's validatePort takes it: a number or numeric string in 0..65535.
function toPort(port, name = 'Port') {
  const n = typeof port === 'string' && port.trim() !== '' ? Number(port) : port;
  if (typeof n !== 'number' || !Number.isInteger(n) || n < 0 || n > 65535) {
    throw new codes.ERR_SOCKET_BAD_PORT(name, port);
  }
  return n;
}

// A string that is not a number names a local socket.
function isPipeName(s) {
  return typeof s === 'string' && (s.trim() === '' || Number.isNaN(Number(s)));
}

// Node's normalizeArgs: [options, callback].
function normalizeArgs(args) {
  if (args.length === 0) return [{}, null];
  const arg0 = args[0];
  let options = {};
  if (typeof arg0 === 'object' && arg0 !== null) {
    options = arg0;
  } else if (isPipeName(arg0)) {
    options.path = arg0;
  } else {
    options.port = arg0;
    if (args.length > 1 && typeof args[1] === 'string') options.host = args[1];
  }
  const cb = args[args.length - 1];
  return [options, typeof cb === 'function' ? cb : null];
}

// An op error from netListen or netConnect as Node reports it.
function netError(raw, syscall) {
  if (raw instanceof Error) return raw;
  if (raw.syscall === 'getaddrinfo') {
    const err = new Error(`getaddrinfo ${raw.code} ${raw.path}`);
    err.errno = raw.errno;
    err.code = raw.code;
    err.syscall = 'getaddrinfo';
    err.hostname = raw.path;
    return err;
  }
  const port = raw.dest === undefined ? undefined : Number(raw.dest);
  return exceptionWithHostPort(raw, syscall, raw.path, port, syscall === 'listen');
}

// --- Socket -----------------------------------------------------------------------------------

class Socket extends Duplex {
  constructor(options = undefined) {
    options = { ...options };
    const allowHalfOpen = Boolean(options.allowHalfOpen);
    super({
      allowHalfOpen,
      // 'close' is emitted with hadError, as Node's sockets do.
      emitClose: false,
      autoDestroy: true,
      decodeStrings: false,
      readableHighWaterMark: options.readableHighWaterMark,
      writableHighWaterMark: options.writableHighWaterMark,
    });
    this.allowHalfOpen = allowHalfOpen;
    this.on('end', onReadableStreamEnd);
    this.connecting = false;
    this.server = null;
    this._server = null;
    this[kRid] = undefined;
    this[kInfo] = {};
    this[kRefed] = true;
    this[kPendingWrite] = null;
    this[kReadWaiting] = false;
    const accepted = options[kAccepted];
    if (accepted) {
      if (options.pauseOnCreate) this.pause();
      this._attach(accepted);
    }
  }

  // Takes the connected stream `info.rid` and starts reading, as Node does once connected.
  _attach(info) {
    this[kRid] = info.rid;
    this[kInfo] = info;
    if (!this[kRefed]) ops.ioRef(info.rid, false);
    if (this[kReadWaiting]) {
      this[kReadWaiting] = false;
      readFromRid(this, info.rid, false);
    } else if (!this.isPaused()) {
      // As Node's afterConnect: start reading unless paused, so a paused socket (like a libuv
      // handle that isn't reading) doesn't keep the process alive.
      this.read(0);
    }
  }

  get pending() {
    return this[kRid] === undefined;
  }

  get readyState() {
    if (this.connecting) return 'opening';
    if (this.readable && this.writable) return 'open';
    if (this.readable && !this.writable) return 'readOnly';
    if (!this.readable && this.writable) return 'writeOnly';
    return 'closed';
  }

  get remoteAddress() {
    return this[kInfo].remoteAddress;
  }

  get remotePort() {
    return this[kInfo].remotePort;
  }

  get remoteFamily() {
    return this[kInfo].remoteFamily;
  }

  get localAddress() {
    return this[kInfo].localAddress;
  }

  get localPort() {
    return this[kInfo].localPort;
  }

  address() {
    const info = this[kInfo];
    if (info.localAddress === undefined) return {};
    return { address: info.localAddress, family: info.remoteFamily, port: info.localPort };
  }

  connect(...args) {
    const [options, cb] = Array.isArray(args[0]) ? args[0] : normalizeArgs(args);
    // A closed socket connects again, as in Node: back to a fresh, undestroyed state.
    if (this.destroyed && !this.connecting) {
      this[kRid] = undefined;
      this[kInfo] = {};
      this[kPendingWrite] = null;
      this[kReadWaiting] = false;
      reopenRid(this);
      this._undestroy();
    }
    if (this.connecting || this[kRid] !== undefined) {
      throw new Error('Socket is already connected or connecting');
    }
    // Undo writeAfterFIN from the last connection.
    if (Object.hasOwn(this, 'write')) delete this.write;
    let target;
    // As in Node: a path makes it a local socket, and must be a string.
    if (options.path) {
      if (typeof options.path !== 'string') {
        throw new codes.ERR_INVALID_ARG_TYPE('options.path', 'string', options.path);
      }
      target = { kind: 'ipc', path: options.path };
    } else {
      if (options.port === undefined) {
        throw new codes.ERR_MISSING_ARGS(['options', 'port', 'path']);
      }
      target = { kind: 'tcp', host: options.host || 'localhost', port: toPort(options.port) };
    }
    if (cb) this.once('connect', cb);
    this.connecting = true;
    ops.netConnect(target).then(
      (info) => {
        if (this.destroyed) {
          ops.ioClose(info.rid);
          return;
        }
        this.connecting = false;
        this._attach(info);
        this.emit('connect');
        this.emit('ready');
        const pending = this[kPendingWrite];
        if (pending) {
          this[kPendingWrite] = null;
          pending();
        }
      },
      (raw) => {
        this.connecting = false;
        if (!this.destroyed) this.destroy(netError(raw, 'connect'));
      },
    );
    return this;
  }

  _read() {
    if (this[kRid] === undefined) {
      this[kReadWaiting] = true;
      return;
    }
    readFromRid(this, this[kRid], false);
  }

  _write(chunk, encoding, callback) {
    if (this[kRid] === undefined) {
      if (this.connecting) {
        // As in Node, the write fails when the socket closes before it connects.
        const onClose = () => callback(new codes.ERR_SOCKET_CLOSED_BEFORE_CONNECTION());
        this.once('close', onClose);
        this[kPendingWrite] = () => {
          this.off('close', onClose);
          this._write(chunk, encoding, callback);
        };
        return;
      }
      callback(new codes.ERR_STREAM_WRITE_AFTER_END());
      return;
    }
    writeToRid(this[kRid], chunk, encoding, callback);
  }

  _final(callback) {
    if (this[kRid] === undefined) {
      if (this.connecting) {
        this[kPendingWrite] = () => this._final(callback);
        return;
      }
      callback();
      return;
    }
    ops.ioShutdown(this[kRid]).then(
      () => callback(),
      // The peer may be gone already; that is no error for end().
      () => callback(),
    );
  }

  _destroy(err, callback) {
    this.connecting = false;
    if (this[kRid] !== undefined) closeRid(this, this[kRid]);
    callback(err);
    // As a libuv close callback: after the loop's check phase, not on this tick.
    setImmediate(() => this.emit('close', Boolean(err)));
  }

  ref() {
    this[kRefed] = true;
    if (this[kRid] !== undefined && !this.destroyed) ops.ioRef(this[kRid], true);
    return this;
  }

  unref() {
    this[kRefed] = false;
    if (this[kRid] !== undefined && !this.destroyed) ops.ioRef(this[kRid], false);
    return this;
  }

  setNoDelay() {
    return this;
  }

  setKeepAlive() {
    return this;
  }
}

// Once the other side has ended, a socket that isn't half-open fails writes with EPIPE, as in
// Node.
function onReadableStreamEnd() {
  if (!this.allowHalfOpen) this.write = writeAfterFIN;
}

function writeAfterFIN(chunk, encoding, cb) {
  if (!this.writableEnded) return Duplex.prototype.write.call(this, chunk, encoding, cb);
  if (typeof encoding === 'function') cb = encoding;
  const er = new Error('This socket has been ended by the other party');
  er.code = 'EPIPE';
  if (typeof cb === 'function') process.nextTick(cb, er);
  this.destroy(er);
  return false;
}

// --- Server -----------------------------------------------------------------------------------

class Server extends EventEmitter {
  constructor(options = undefined, connectionListener = undefined) {
    super();
    if (typeof options === 'function') {
      connectionListener = options;
      options = {};
    } else if (options == null) {
      options = {};
    } else if (typeof options !== 'object') {
      throw new codes.ERR_INVALID_ARG_TYPE('options', 'Object', options);
    }
    this.allowHalfOpen = Boolean(options.allowHalfOpen);
    this.pauseOnConnect = Boolean(options.pauseOnConnect);
    if (connectionListener) this.on('connection', connectionListener);
    this._connections = 0;
    this[kRid] = undefined;
    this[kAddress] = null;
    this[kRefed] = true;
  }

  get listening() {
    return this[kRid] !== undefined;
  }

  listen(...args) {
    let [options, cb] = normalizeArgs(args);
    if (typeof options.port === 'object' && options.port !== null) {
      options = options.port;
    }
    if (cb) this.once('listening', cb);
    if (this.listening) throw new codes.ERR_SERVER_ALREADY_LISTEN();
    let target;
    // As in Node: a path makes it a local socket, and must be a string.
    if (options.path) {
      if (typeof options.path !== 'string') {
        throw new codes.ERR_INVALID_ARG_TYPE('options.path', 'string', options.path);
      }
      target = { kind: 'ipc', path: options.path };
    } else {
      // listen(), listen(cb) and listen(null) take a random port.
      const port = typeof args[0] === 'function' || options.port === undefined || options.port === null ?
        0 :
        toPort(options.port, 'options.port');
      target = { kind: 'tcp', port };
      if (options.host) target.host = String(options.host);
    }
    let result;
    try {
      result = this[kListen](target);
    } catch (raw) {
      const err = netError(raw, 'listen');
      process.nextTick(() => this.emit('error', err));
      return this;
    }
    this[kRid] = result.rid;
    this[kAddress] = result.address;
    if (!this[kRefed]) this[kRefHandle](result.rid, false);
    process.nextTick(() => {
      if (this[kRid] === result.rid) this.emit('listening');
    });
    this[kStart]();
    return this;
  }

  [kListen](target) {
    return ops.netListen(target);
  }

  [kRefHandle](rid, refed) {
    ops.netRef(rid, refed);
  }

  [kCloseHandle](rid) {
    ops.netClose(rid);
  }

  // Takes connections until the server closes. Each 'connection' is emitted on a tick of its own,
  // so a listener that throws is an uncaught exception, as in Node. A failed accept is emitted as
  // 'error' and accepting goes on.
  [kStart]() {
    const rid = this[kRid];
    ops.netAccept(rid).then(
      (info) => {
        if (info === null) return;
        const socket = new Socket({
          allowHalfOpen: this.allowHalfOpen,
          pauseOnCreate: this.pauseOnConnect,
          [kAccepted]: info,
        });
        socket.server = this;
        socket._server = this;
        this._connections++;
        socket.once('close', () => {
          this._connections--;
          if (!this.listening) this._emitCloseIfDrained();
        });
        if (this[kRid] === rid) this[kStart]();
        process.nextTick(() => this.emit('connection', socket));
      },
      (raw) => {
        // As Node: report it and keep accepting. The op already paused before failing.
        if (this[kRid] === rid) this[kStart]();
        this.emit('error', errnoException(raw, 'accept'));
      },
    );
  }

  address() {
    const address = this[kAddress];
    if (!this.listening) return null;
    return typeof address === 'string' ? address : { ...address };
  }

  close(cb = undefined) {
    if (typeof cb === 'function') {
      if (!this.listening) {
        this.once('close', function close() {
          cb(new codes.ERR_SERVER_NOT_RUNNING());
        });
      } else {
        this.once('close', cb);
      }
    }
    if (this.listening) {
      const rid = this[kRid];
      this[kRid] = undefined;
      this[kCloseHandle](rid);
      // A closing libuv handle keeps Node's loop alive until its close callback, a turn later
      // ('beforeExit' listeners rely on it); the op closes at once, so an immediate stands in.
      setImmediate(() => {});
    }
    this._emitCloseIfDrained();
    return this;
  }

  _emitCloseIfDrained() {
    if (this.listening || this._connections > 0) return;
    process.nextTick(() => this.emit('close'));
  }

  getConnections(cb) {
    process.nextTick(cb, null, this._connections);
    return this;
  }

  ref() {
    this[kRefed] = true;
    if (this.listening) this[kRefHandle](this[kRid], true);
    return this;
  }

  unref() {
    this[kRefed] = false;
    if (this.listening) this[kRefHandle](this[kRid], false);
    return this;
  }
}

function createServer(options, connectionListener) {
  return new Server(options, connectionListener);
}

function connect(...args) {
  const normalized = normalizeArgs(args);
  const socket = new Socket(normalized[0]);
  return socket.connect(normalized);
}

const CallableSocket = callable(Socket);

module.exports = {
  Server: callable(Server),
  Socket: CallableSocket,
  Stream: CallableSocket,
  createServer,
  connect,
  createConnection: connect,
};
