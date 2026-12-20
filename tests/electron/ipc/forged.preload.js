const { contextBridge, ipcRenderer } = require('electron');
contextBridge.exposeInMainWorld('api', {
  on: (channel, listener) => ipcRenderer.on(channel, (_event, ...args) => listener(...args)),
  finish: () => ipcRenderer.invoke('finish'),
});
