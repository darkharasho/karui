'use strict';
// `ipcMain`: `on`/`once` listeners for `ipcRenderer.send`, and one handler per channel for
// `ipcRenderer.invoke`. Failures reach the page the way Electron's do: a rejection with the message
// `Error invoking remote method '<channel>': <error as a string>`.

const EventEmitter = require('node/events');

function describeError(err) {
  try {
    return String(err);
  } catch {
    return 'Error';
  }
}

class IpcMain extends EventEmitter {
  constructor() {
    super();
    this._handlers = new Map();
  }

  handle(channel, listener) {
    if (typeof listener !== 'function') throw new TypeError('listener must be a function');
    if (this._handlers.has(channel)) {
      throw new Error(`Attempted to register a second handler for '${channel}'`);
    }
    this._handlers.set(channel, listener);
  }

  handleOnce(channel, listener) {
    this.handle(channel, (event, ...args) => {
      this.removeHandler(channel);
      return listener(event, ...args);
    });
  }

  removeHandler(channel) {
    this._handlers.delete(channel);
  }

  _event(wc) {
    return {
      sender: wc,
      senderFrame: wc.mainFrame,
      processId: wc.mainFrame.processId,
      frameId: wc.mainFrame.routingId,
      returnValue: undefined,
      reply: (channel, ...args) => wc.send(channel, ...args),
    };
  }

  // A decoded message from `wc`'s page: `{ k: 'send' | 'invoke', channel, args, id? }`.
  _dispatch(wc, message) {
    if (message.k === 'send') {
      this.emit(message.channel, this._event(wc), ...message.args);
    } else if (message.k === 'invoke') {
      this._invoke(wc, message);
    }
  }

  async _invoke(wc, { id, channel, args }) {
    const handler = this._handlers.get(channel);
    const fail = (err) => {
      wc._post({ k: 'reply', id, ok: false, error: `Error invoking remote method '${channel}': ${describeError(err)}` });
    };
    if (!handler) {
      fail(new Error(`No handler registered for '${channel}'`));
      return;
    }
    let value;
    try {
      value = await handler(this._event(wc), ...args);
    } catch (err) {
      console.error(`Error occurred in handler for '${channel}':`, err);
      fail(err);
      return;
    }
    try {
      wc._post({ k: 'reply', id, ok: true, value });
    } catch (err) {
      fail(err);
    }
  }
}

const ipcMain = new IpcMain();

module.exports = { ipcMain };
