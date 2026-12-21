'use strict';
// The IPC wire: how a message becomes text and back. With the native structured clone (v2) the
// message is cloned by the engine and travels as the envelope
//   {"v":2,"channel":<the message's channel if a string, else null>,"sc":"<base64>"}
// where `channel` lets the host route without reading `sc`. Without it (`native` is null) messages
// use the JS codec (v1, `shared/codec`). `decode` always reads v1, and reads v2 when it has the
// native.
//
// Like codec.js it runs in pages that may have replaced any global, so it takes every built-in it
// uses once, at load. It is plain CommonJS and needs only `shared/codec`.

const codec = require('shared/codec');

const {
  JSON: { parse: jsonParse, stringify: jsonStringify },
  Error: ErrorCtor,
  String: StringCtor,
  Reflect: { apply },
} = globalThis;
const stringSlice = StringCtor.prototype.slice;

const V2_PREFIX = '{"v":2,';

const isV2 = (text) => typeof text === 'string' && apply(stringSlice, text, [0, V2_PREFIX.length]) === V2_PREFIX;

// `native` is `{ serialize, deserialize }` (the engine's cloneSerialize and cloneDeserialize), or
// null to stay on the JS codec.
function createWire(native) {
  if (!native) {
    return {
      encode: codec.encode,
      decode(text) {
        if (isV2(text)) throw new ErrorCtor('karui: v2 IPC message without the native codec');
        return codec.decode(text);
      },
    };
  }
  const { serialize, deserialize } = native;
  return {
    encode(message) {
      const channel = message !== null && typeof message === 'object' && typeof message.channel === 'string' ? message.channel : null;
      let sc;
      try {
        sc = serialize(message);
      } catch (err) {
        if (err !== null && typeof err === 'object' && typeof err.dataCloneError === 'string') {
          throw new ErrorCtor('An object could not be cloned.');
        }
        throw err;
      }
      return jsonStringify({ v: 2, channel, sc });
    },
    decode(text) {
      if (!isV2(text)) return codec.decode(text);
      const envelope = jsonParse(text);
      if (envelope === null || typeof envelope !== 'object' || typeof envelope.sc !== 'string') {
        throw new ErrorCtor('Malformed IPC payload');
      }
      return deserialize(envelope.sc);
    },
  };
}

module.exports = { createWire };
