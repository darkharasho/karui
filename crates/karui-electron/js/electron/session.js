'use strict';
// `session`: the default session and partitions. Every partition shares the default session's
// storage in this version (warned about once), and `protocol` is the same object everywhere. There
// is no HTTP cache, so `fromPartition`'s `{ cache: false }` changes nothing.

const EventEmitter = require('node/events');
const { protocol } = require('electron/protocol');

let partitionWarned = false;

class Session extends EventEmitter {
  constructor(partition) {
    super();
    this.partition = partition;
    this.protocol = protocol;
    this._userAgent = '';
  }

  setUserAgent(userAgent) {
    this._userAgent = String(userAgent);
  }

  getUserAgent() {
    return this._userAgent;
  }

  clearCache() {
    return Promise.resolve();
  }
}

const sessions = new Map();
const defaultSession = new Session('');
sessions.set('', defaultSession);

function fromPartition(partition) {
  partition = String(partition);
  if (!partitionWarned) {
    partitionWarned = true;
    console.warn('KarUI: session partitions share the default session in this version');
  }
  let session = sessions.get(partition);
  if (!session) sessions.set(partition, (session = new Session(partition)));
  return session;
}

module.exports = {
  Session,
  session: {
    get defaultSession() {
      return defaultSession;
    },
    fromPartition,
  },
};
