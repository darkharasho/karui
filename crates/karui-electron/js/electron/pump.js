'use strict';
// The link to the UI: commands out (`send`), events in (`on`). The pump is a pending async op from
// startup until the UI closes its end (after `quit`), so the process lives until the app quits.

const { ops } = internal;

const handlers = new Map();
let started = false;

// Privileged schemes collected before `ready` (protocol.js); setup.js sends them before `start`.
const schemes = [];

function send(command) {
  return ops.uiSend(command);
}

// `on('windowState', (event) => ...)`: several handlers per type run in order.
function on(type, handler) {
  let list = handlers.get(type);
  if (!list) handlers.set(type, (list = []));
  list.push(handler);
}

function dispatch(event) {
  const list = handlers.get(event.type);
  if (!list) return;
  for (const handler of list.slice()) {
    try {
      handler(event);
    } catch (err) {
      // Reported as an uncaught exception, as an error thrown by any other callback.
      process.nextTick(() => {
        throw err;
      });
    }
  }
}

async function run() {
  for (;;) {
    const event = await ops.uiNext();
    if (event === null) return;
    // The UI saw every page go quiet: give memory back. Not an Electron event, so no handler.
    if (event.type === 'gcHint') {
      ops.gcShrink();
      continue;
    }
    dispatch(event);
  }
}

function start() {
  if (started) return;
  started = true;
  run().catch((err) => {
    process.nextTick(() => {
      throw err;
    });
  });
}

module.exports = { send, on, start, schemes };
