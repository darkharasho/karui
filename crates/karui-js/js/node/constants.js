'use strict';

// node:constants, deprecated but still loaded by graceful-fs: the file-system constants and the
// signal numbers. Node also lists its errno and OpenSSL constants here.

module.exports = { ...internal.ops.childSignals(), ...internal.ops.fsConstants() };
