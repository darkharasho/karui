const { contextBridge, ipcRenderer } = require('electron');
let outcome = 'loaded';
try {
  require('fs');
} catch (err) {
  outcome = 'threw';
}
contextBridge.exposeInMainWorld('api', { outcome, finish: () => ipcRenderer.invoke('finish') });
