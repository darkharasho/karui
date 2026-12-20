'use strict';
// Shared by the cases under tests/electron: `openTestWindow` makes a window that shows a generated
// page, prints the page's console lines as `[renderer] <message>`, and resolves when the page has
// loaded. `describe(value)` (_describe.js) is a global of the page and the preload. It runs under
// Electron and under Rustron.
//
//   const { openTestWindow } = require('../_harness');
//   openTestWindow({ preload: path.join(__dirname, 'x.preload.js'), page: path.join(__dirname, 'x.page.js') })
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { BrowserWindow } = require('electron');

const describeSource = fs.readFileSync(path.join(__dirname, '_describe.js'), 'utf8');

function consoleText(args) {
  // Electron 35+ passes one event object; older versions pass (event, level, message, ...).
  const first = args[0];
  if (first && typeof first.message === 'string') return first.message;
  return args[2];
}

// The page script is inlined in a data: URL, so the page needs no file of its own.
async function openTestWindow({ preload, page, show = false, webPreferences = {}, options = {} } = {}) {
  const script = describeSource + (page ? fs.readFileSync(page, 'utf8').replace(/<\/script/gi, '<\\/script') : '');
  // The preload gets `describe` too: it is copied next to a temporary file.
  let preloadPath = preload;
  if (preload) {
    const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'rustron-preload-'));
    preloadPath = path.join(dir, path.basename(preload));
    fs.writeFileSync(preloadPath, describeSource + fs.readFileSync(preload, 'utf8'));
  }
  const html = `<!doctype html><html><head><meta charset="utf-8"><title>test</title></head><body><script>\n${script}\n</script></body></html>`;
  const win = new BrowserWindow({
    show,
    width: 400,
    height: 300,
    ...options,
    webPreferences: { ...(preloadPath ? { preload: preloadPath } : {}), contextIsolation: true, sandbox: true, ...webPreferences },
  });
  win.webContents.on('console-message', (...args) => console.log(`[renderer] ${consoleText(args)}`));
  const loaded = new Promise((resolve) => win.webContents.once('did-finish-load', resolve));
  await win.loadURL(`data:text/html;charset=utf-8,${encodeURIComponent(html)}`);
  await loaded;
  return win;
}

module.exports = { openTestWindow };
