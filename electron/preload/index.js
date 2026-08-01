const { contextBridge, ipcRenderer, webUtils } = require('electron')

// Narrow bridge from the isolated renderer to Node. Exposes RPC plus constrained
// push subscriptions for transfer progress and player state; no Node primitives
// leak to the page.
contextBridge.exposeInMainWorld('pikpak', {
  invoke: (moduleName, methodName, ...args) =>
    ipcRenderer.invoke('pikpak:invoke', moduleName, methodName, ...args),
  loginWithGoogle: () => ipcRenderer.invoke('pikpak:google-login'),
  loginWithProvider: (methodKey) => ipcRenderer.invoke('pikpak:provider-login', methodKey),
  openMediaViewer: (file, playlist) => ipcRenderer.invoke('pikpak:open-media-viewer', file, playlist),
  resizeMediaViewer: (size) => ipcRenderer.invoke('pikpak:resize-media-viewer', size),
  loadSubtitle: () => ipcRenderer.invoke('pikpak:load-subtitle'),
  loadCloudSubtitle: (subtitleFileId, subtitleName, expectedMediaFileId) =>
    ipcRenderer.invoke('pikpak:load-cloud-subtitle', subtitleFileId, subtitleName, expectedMediaFileId),
  setMediaViewerAlwaysOnTop: (enabled) =>
    ipcRenderer.invoke('pikpak:set-media-viewer-always-on-top', !!enabled),
  createCloudTaskFromTorrent: (parentId) =>
    ipcRenderer.invoke('pikpak:create-cloud-task-from-torrent', String(parentId || '')),
  consumeIncomingIntents: () => ipcRenderer.invoke('pikpak:consume-incoming-intents'),
  writeClipboard: (text) => ipcRenderer.invoke('pikpak:write-clipboard', String(text || '')),
  queueUploadSelection: (kind, parentId) =>
    ipcRenderer.invoke('pikpak:queue-upload-selection', String(kind || ''), String(parentId || '')),
  queueDroppedUpload: (files, parentId) => {
    const paths = Array.from(files || []).map(file => {
      try { return webUtils.getPathForFile(file) } catch { return '' }
    }).filter(Boolean)
    return ipcRenderer.invoke('pikpak:prepare-dropped-upload', paths)
      .then(token => ipcRenderer.invoke('pikpak:queue-dropped-upload', token, String(parentId || '')))
  },
  onTransferMessage: (handler) => {
    if (typeof handler !== 'function') return () => {}
    const listener = (_event, message) => handler(message)
    ipcRenderer.on('pikpak:transfer-message', listener)
    return () => ipcRenderer.removeListener('pikpak:transfer-message', listener)
  },
  onPlayerEvent: (handler) => {
    if (typeof handler !== 'function') return () => {}
    const listener = (_event, payload) => handler(payload)
    ipcRenderer.on('pikpak:player-event', listener)
    return () => ipcRenderer.removeListener('pikpak:player-event', listener)
  },
})
