'use strict';

// The WHATWG streams: the vendored web-streams-polyfill's classes (js/vendor/web-streams.js), shown
// by util.inspect as Node shows its own, plus TextEncoderStream and TextDecoderStream. Every
// built-in that uses streams goes through this module, so there is one set of classes.

const vendored = require('vendor/web-streams');
const { TextEncoder, TextDecoder } = require('internal/web/text');

const { ReadableStream, WritableStream, TransformStream, ReadableByteStreamController } = vendored;
const kInspect = Symbol.for('nodejs.util.inspect.custom');

// The polyfill's state slots (`_state`, `_readableStreamController`...) stand for the spec's.
function defineInspect(Class, describe) {
  Object.defineProperty(Class.prototype, kInspect, {
    value(depth, options, inspect) {
      return `${Class.name} ${inspect(describe(this), options)}`;
    },
    configurable: true,
    writable: true,
  });
}

defineInspect(ReadableStream, (stream) => ({
  locked: stream.locked,
  state: stream._state,
  supportsBYOB: stream._readableStreamController instanceof ReadableByteStreamController,
}));
defineInspect(WritableStream, (stream) => ({ locked: stream.locked, state: stream._state }));
defineInspect(TransformStream, (stream) => ({
  readable: stream.readable,
  writable: stream.writable,
  backpressure: stream._backpressure,
}));

// TextEncoderStream and TextDecoderStream (WHATWG Encoding): a TransformStream of strings to
// UTF-8 bytes, or of bytes to strings.
class TextEncoderStream {
  #transform;

  constructor() {
    const encoder = new TextEncoder();
    // A high surrogate that ended the last chunk, waiting for its low half.
    let pending = '';
    this.#transform = new TransformStream({
      transform(chunk, controller) {
        let text = pending + `${chunk}`;
        pending = '';
        const last = text.charCodeAt(text.length - 1);
        if (last >= 0xd800 && last <= 0xdbff) {
          pending = text.slice(-1);
          text = text.slice(0, -1);
        }
        if (text.length > 0) controller.enqueue(encoder.encode(text));
      },
      flush(controller) {
        if (pending !== '') controller.enqueue(encoder.encode(pending));
      },
    });
  }

  get encoding() {
    return 'utf-8';
  }

  get readable() {
    return this.#transform.readable;
  }

  get writable() {
    return this.#transform.writable;
  }

  get [Symbol.toStringTag]() {
    return 'TextEncoderStream';
  }

  [kInspect](depth, options, inspect) {
    return `TextEncoderStream ${inspect({ encoding: this.encoding, readable: this.readable, writable: this.writable }, options)}`;
  }
}

class TextDecoderStream {
  #decoder;
  #transform;

  constructor(label = 'utf-8', options = {}) {
    const decoder = new TextDecoder(label, options);
    this.#decoder = decoder;
    this.#transform = new TransformStream({
      transform(chunk, controller) {
        const text = decoder.decode(chunk, { stream: true });
        if (text !== '') controller.enqueue(text);
      },
      flush(controller) {
        const text = decoder.decode();
        if (text !== '') controller.enqueue(text);
      },
    });
  }

  get encoding() {
    return this.#decoder.encoding;
  }

  get fatal() {
    return this.#decoder.fatal;
  }

  get ignoreBOM() {
    return this.#decoder.ignoreBOM;
  }

  get readable() {
    return this.#transform.readable;
  }

  get writable() {
    return this.#transform.writable;
  }

  get [Symbol.toStringTag]() {
    return 'TextDecoderStream';
  }

  [kInspect](depth, options, inspect) {
    const shown = {
      encoding: this.encoding,
      fatal: this.fatal,
      ignoreBOM: this.ignoreBOM,
      readable: this.readable,
      writable: this.writable,
    };
    return `TextDecoderStream ${inspect(shown, options)}`;
  }
}

module.exports = { ...vendored, TextEncoderStream, TextDecoderStream };
