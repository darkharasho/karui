const { contextBridge, ipcRenderer } = require('electron');
contextBridge.exposeInMainWorld('api', { finish: () => ipcRenderer.invoke('finish') });
