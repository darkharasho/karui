const { contextBridge, ipcRenderer } = require('electron');
contextBridge.exposeInMainWorld('api', { pick: () => ipcRenderer.invoke('pick') });
