'use strict';
// `Notification`: a freedesktop notification (Linux) or a toast (Windows). The ops show and close
// it; its events come back through `notificationNext`. `silent` is kept but not applied.

const EventEmitter = require('node/events');
const { makeEvent } = require('electron/event');

const { ops } = internal;

// The shown notifications that can still get events, by id.
const shown = new Map();
let lastId = 0;
let listening = false;

async function listen() {
  for (;;) {
    const { id, kind } = await ops.notificationNext();
    const notification = shown.get(id);
    if (!notification) continue;
    if (kind === 'close' || kind === 'failed') shown.delete(id);
    try {
      if (kind === 'failed') notification.emit(kind, makeEvent(), 'The notification could not be shown');
      else notification.emit(kind, makeEvent());
    } catch (err) {
      process.nextTick(() => {
        throw err;
      });
    }
  }
}

class Notification extends EventEmitter {
  constructor(options = {}) {
    super();
    this.title = options.title || '';
    this.body = options.body || '';
    // A path or a theme icon name; a NativeImage is not supported.
    this.icon = options.icon;
    this.silent = Boolean(options.silent);
    this._id = 0;
  }

  static isSupported() {
    return ops.notificationSupported();
  }

  // Showing again replaces the earlier one, as in Electron.
  show() {
    if (shown.delete(this._id)) ops.notificationClose(this._id);
    this._id = ++lastId;
    shown.set(this._id, this);
    if (!listening) {
      listening = true;
      listen().catch((err) => {
        process.nextTick(() => {
          throw err;
        });
      });
    }
    const icon = typeof this.icon === 'string' ? this.icon : '';
    ops.notificationShow(this._id, String(this.title), String(this.body), icon);
  }

  close() {
    if (shown.has(this._id)) ops.notificationClose(this._id);
  }
}

module.exports = { Notification };
