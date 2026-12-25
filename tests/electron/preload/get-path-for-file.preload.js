const { contextBridge, ipcRenderer, webUtils } = require('electron');
contextBridge.exposeInMainWorld('files', {
  pathOf: (file) => webUtils.getPathForFile(file),
  finish: () => ipcRenderer.invoke('finish'),
});
