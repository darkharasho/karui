const { ipcRenderer } = require("electron");
ipcRenderer.send("early-ping", 1);
