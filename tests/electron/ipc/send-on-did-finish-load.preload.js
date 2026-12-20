// Holds events until the page subscribes, as HML's preload does (its MAX_EARLY_EVENTS pattern).
const { contextBridge, ipcRenderer } = require('electron');
const MAX_EARLY_EVENTS = 50;
const early = [];
let subscriber = null;
ipcRenderer.on('early', (_event, ...args) => {
  if (subscriber) subscriber(...args);
  else if (early.length < MAX_EARLY_EVENTS) early.push(args);
});
contextBridge.exposeInMainWorld('api', {
  subscribe(callback) {
    subscriber = callback;
    for (const args of early.splice(0)) callback(...args);
  },
  finish: () => ipcRenderer.invoke('finish'),
});
