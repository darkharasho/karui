'use strict';

// node:stream: the `readable-stream` package (js/vendor/readable-stream.js), Node's own streams
// code published for other runtimes. Its lib/stream.js has the shape of node:stream: the legacy
// `Stream` class with Readable, Writable, Duplex, Transform, PassThrough, pipeline, finished,
// compose, promises... on it.

module.exports = require('vendor/readable-stream');
