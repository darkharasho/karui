'use strict';
// `ipcRenderer` (decision D3/D4): messages are codec text, sent through `post` and received through
// `deliver`. `invoke` replies are matched by id; `event`s go to the channel's listeners as
// `(event, ...args)`.

const codec = require('shared/codec');
const { Emitter } = require('renderer/emitter');

const { Map, Promise, Error } = globalThis;

function createIpcRenderer(post) {
  const pending = new Map();
  let nextId = 1;

  class IpcRenderer extends Emitter {
    invoke(channel, ...args) {
      return new Promise((resolve, reject) => {
        const id = nextId++;
        let text;
        try {
          text = codec.encode({ k: 'invoke', id, channel: String(channel), args });
        } catch (err) {
          reject(err);
          return;
        }
        pending.set(id, { resolve, reject });
        post(text);
      });
    }

    send(channel, ...args) {
      post(codec.encode({ k: 'send', channel: String(channel), args }));
    }

    sendSync() {
      throw new Error('ipcRenderer.sendSync is not supported by Rustron');
    }

    postMessage() {
      throw new Error('ipcRenderer.postMessage is not supported by Rustron');
    }
  }
  const ipcRenderer = new IpcRenderer();

  // Called with the text of a message from the main process.
  function deliver(text) {
    const message = codec.decode(text);
    if (message.k === 'reply') {
      const entry = pending.get(message.id);
      if (!entry) return;
      pending.delete(message.id);
      if (message.ok) entry.resolve(message.value);
      else entry.reject(new Error(message.error));
    } else if (message.k === 'event') {
      ipcRenderer.emit(message.channel, { sender: ipcRenderer, senderId: 0 }, ...message.args);
    }
  }

  return { ipcRenderer, deliver };
}

module.exports = { createIpcRenderer };
