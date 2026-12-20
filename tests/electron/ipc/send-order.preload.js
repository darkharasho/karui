const { contextBridge, ipcRenderer } = require('electron');
contextBridge.exposeInMainWorld('api', {
  // Results are described inside the preload, so the bridge only carries strings.
  invoke: async (channel, ...args) => describe(await ipcRenderer.invoke(channel, ...args)),
  invokeRaw: (channel, ...args) => ipcRenderer.invoke(channel, ...args),
  send: (channel, ...args) => ipcRenderer.send(channel, ...args),
  on: (channel, listener) => ipcRenderer.on(channel, (_event, ...args) => listener(...args)),
});
