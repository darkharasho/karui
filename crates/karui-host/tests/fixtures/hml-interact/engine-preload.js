// Electron only, ahead of HML's own preload: for a parity screen that asks for it, HML's preload
// finds KarUI's version and so names the engine `karui`, and both engines lay out the same page.
// electron-bounds.mjs sets the key, and checks the name the page got.
'use strict'
if (window.localStorage.getItem('karui-parity-engine') === 'karui') {
  Object.defineProperty(process.versions, 'karui', { value: 'parity', configurable: true })
}
