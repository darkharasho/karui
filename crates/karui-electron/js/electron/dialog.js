'use strict';
// `dialog`: file dialogs go to the UI (it owns the parent window); message boxes print to stderr.

const pump = require('electron/pump');

let nextId = 1;
const pending = new Map();

function plain(options) {
  return options === undefined ? {} : JSON.parse(JSON.stringify(options));
}

// `(win?, options)` as Electron takes them.
function split(args) {
  const [first, second] = args;
  if (first && typeof first === 'object' && first.webContents) return [first, second];
  return [null, first];
}

function ask(kind, win, options) {
  if (win && win.isDestroyed()) throw new Error('Object has been destroyed');
  return new Promise((resolve) => {
    const requestId = nextId++;
    pending.set(requestId, resolve);
    pump.send({ type: 'showDialog', requestId, windowId: win ? win.id : undefined, kind, options: plain(options) });
  });
}

const dialog = {
  async showOpenDialog(...args) {
    const [win, options] = split(args);
    const result = await ask('open', win, options);
    return { canceled: result.canceled, filePaths: result.canceled ? [] : result.filePaths };
  },

  async showSaveDialog(...args) {
    const [win, options] = split(args);
    const result = await ask('save', win, options);
    return { canceled: result.canceled, filePath: result.canceled ? '' : result.filePath ?? '' };
  },

  async showMessageBox(...args) {
    const [, options] = split(args);
    process.stderr.write(`dialog.showMessageBox: ${options && options.message}\n`);
    return { response: 0, checkboxChecked: false };
  },

  showErrorBox(title, content) {
    process.stderr.write(`${title}: ${content}\n`);
  },
};

pump.on('dialogResult', (e) => {
  const resolve = pending.get(e.requestId);
  if (!resolve) return;
  pending.delete(e.requestId);
  resolve({ canceled: e.canceled, filePaths: e.filePaths, filePath: e.filePath });
});

module.exports = { dialog };
