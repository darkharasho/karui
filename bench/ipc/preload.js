const { contextBridge, ipcRenderer } = require('electron');
contextBridge.exposeInMainWorld('api', {
  ping: (value) => ipcRenderer.invoke('ping', value),
  payload: () => ipcRenderer.invoke('payload'),
  done: () => ipcRenderer.invoke('done'),
});
