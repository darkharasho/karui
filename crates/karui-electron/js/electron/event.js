'use strict';
// The event object of Electron's cancellable app events: `preventDefault()` and `defaultPrevented`.

function makeEvent() {
  return {
    defaultPrevented: false,
    preventDefault() {
      this.defaultPrevented = true;
    },
  };
}

module.exports = { makeEvent };
