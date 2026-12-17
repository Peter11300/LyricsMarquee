'use strict';

const { contextBridge, ipcRenderer } = require('electron');

contextBridge.exposeInMainWorld('lyricsAPI', {
  onStateUpdate: (callback) => {
    const handler = (_event, payload) => callback(payload);
    ipcRenderer.on('state:update', handler);
    return () => ipcRenderer.removeListener('state:update', handler);
  },
  requestInitialState: () => ipcRenderer.invoke('state:get'),
  lockPosition: () => ipcRenderer.send('window:lock'),
  submitManualSearch: (query) => ipcRenderer.invoke('lyrics:manualSearch', query),
  clearManualOverride: () => ipcRenderer.send('lyrics:clearManual'),
  closeSearchWindow: () => ipcRenderer.send('search:close')
});
