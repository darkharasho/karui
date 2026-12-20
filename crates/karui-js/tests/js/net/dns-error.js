'use strict';
// A host name that doesn't resolve is an ENOTFOUND error (errno -3008, libuv's EAI_NONAME), for
// net.connect and for fetch. A 64-character label never resolves, even offline.
// (Node's test-net-dns-error.js.)
const net = require('net');

const host = '*'.repeat(64);
net.connect(42, host).on('error', (err) => {
  console.log('net', err.message === `getaddrinfo ENOTFOUND ${host}`, err.code, err.errno, err.syscall,
              err.hostname === host);
  fetch(`http://${host}/`).catch((err) => {
    console.log('fetch', err.name, err.message, err.cause.code, err.cause.errno, err.cause.syscall);
  });
});
