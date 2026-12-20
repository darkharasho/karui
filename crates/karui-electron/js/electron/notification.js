'use strict';
// `Notification`: not supported in this version (D10): it can be made, and does nothing.

const EventEmitter = require('node/events');

class Notification extends EventEmitter {
  constructor(options = {}) {
    super();
    this.title = options.title || '';
    this.body = options.body || '';
  }

  static isSupported() {
    return false;
  }

  show() {}

  close() {}
}

module.exports = { Notification };
