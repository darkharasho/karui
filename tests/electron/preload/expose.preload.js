const { contextBridge, ipcRenderer } = require('electron');
contextBridge.exposeInMainWorld('api', {
  f: (x) => x * 2,
  n: 1,
  nested: { g: () => 'g', deep: { s: 'str' } },
  list: [1, 'two', { three: 3 }],
  finish: () => ipcRenderer.invoke('finish'),
});
try {
  contextBridge.exposeInMainWorld('api', {});
} catch (err) {
  contextBridge.exposeInMainWorld('secondExposeError', String(err.message));
}
