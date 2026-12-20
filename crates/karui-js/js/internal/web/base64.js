'use strict';

// atob and btoa (HTML's forgiving-base64), on the text ops (src/ops/text.rs). Strings are
// "binary strings": one character per byte.

const { ops } = internal;
const { coded } = require('internal/errors');
const { DOMException } = require('internal/web/dom_exception');
const { encodeString } = require('internal/web/text');

function requireArgument(args, name) {
  if (args.length === 0) throw coded(TypeError, 'ERR_MISSING_ARGS', `The "${name}" argument must be specified`);
}

function btoa(input) {
  requireArgument(arguments, 'input');
  const text = `${input}`;
  for (let i = 0; i < text.length; i++) {
    if (text.charCodeAt(i) > 0xff) throw new DOMException('Invalid character', 'InvalidCharacterError');
  }
  return ops.textDecode(encodeString(text, 'latin1'), 'base64');
}

const ASCII_WHITESPACE = /[\t\n\f\r ]+/g;
const BASE64 = /^[A-Za-z0-9+/]*$/;

function atob(input) {
  requireArgument(arguments, 'input');
  let text = `${input}`.replace(ASCII_WHITESPACE, '');
  if (text.length % 4 === 0) text = text.replace(/==?$/, '');
  if (text.length % 4 === 1 || !BASE64.test(text)) {
    throw new DOMException('The string to be decoded is not correctly encoded.', 'InvalidCharacterError');
  }
  return ops.textDecode(ops.textEncode(text, 'base64'), 'latin1');
}

module.exports = { atob, btoa };
