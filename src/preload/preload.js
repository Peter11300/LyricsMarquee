'use strict';

const { contextBridge, ipcRenderer } = require('electron');

contextBridge.exposeInMainWorld('lyricsAPI', {
  onStateUpdate: (callback) => {
    const handler = (_event, payload) => callback(payload);
    ipcRenderer.on('state:update', handler);
    return () => ipcRenderer.removeListener('state:update', handler);
  },
  onOverlayNotice: (callback) => {
    const handler = (_event, text) => callback(text);
    ipcRenderer.on('overlay:notice', handler);
    return () => ipcRenderer.removeListener('overlay:notice', handler);
  },
  requestInitialState: () => ipcRenderer.invoke('state:get'),
  lockPosition: () => ipcRenderer.send('window:lock'),
  startOverlayResize: (edge) => ipcRenderer.send('overlay:resizeStart', edge),
  moveOverlayResize: () => ipcRenderer.send('overlay:resizeMove'),
  endOverlayResize: () => ipcRenderer.send('overlay:resizeEnd'),
  resetOverlayWidth: () => ipcRenderer.send('overlay:resizeReset'),
  submitManualSearch: (query) => ipcRenderer.invoke('lyrics:manualSearch', query),
  clearManualOverride: () => ipcRenderer.send('lyrics:clearManual'),
  closeSearchWindow: () => ipcRenderer.send('search:close'),

  // Quick Control Center / Welcome Panel APIs
  updateSetting: (key, value, relayout = false) => ipcRenderer.invoke('settings:set', { key, value, relayout }),
  toggleVisible: () => ipcRenderer.invoke('action:toggleVisible'),
  toggleUnlockDrag: () => ipcRenderer.invoke('action:toggleUnlockDrag'),
  openSearchWindow: () => ipcRenderer.invoke('action:openSearch'),
  setAutoLaunch: (enabled) => ipcRenderer.invoke('system:setAutoLaunch', Boolean(enabled)),
  getEngineStatus: () => ipcRenderer.invoke('engine:status'),
  installAudioEngine: () => ipcRenderer.invoke('engine:install'),
  onEngineProgress: (callback) => {
    const handler = (_event, info) => callback(info);
    ipcRenderer.on('engine:progress', handler);
    return () => ipcRenderer.removeListener('engine:progress', handler);
  },
  checkForUpdates: () => ipcRenderer.invoke('update:check'),
  installUpdate: () => ipcRenderer.invoke('update:install'),
  onUpdateProgress: (callback) => {
    const handler = (_event, info) => callback(info);
    ipcRenderer.on('update:progress', handler);
    return () => ipcRenderer.removeListener('update:progress', handler);
  },
  openExternalUrl: (url) => ipcRenderer.send('shell:openExternal', url),
  closeWelcomeWindow: () => ipcRenderer.send('welcome:close'),
  fitWelcomeHeight: (height) => ipcRenderer.send('welcome:fitHeight', height)
});
