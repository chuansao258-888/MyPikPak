const { contextBridge, ipcRenderer } = require('electron')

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
  setMediaViewerAlwaysOnTop: (enabled) =>
    ipcRenderer.invoke('pikpak:set-media-viewer-always-on-top', !!enabled),
  onTransfersChanged: (handler) => {
    if (typeof handler !== 'function') return () => {}
    const listener = (_event, snapshots) => handler(snapshots)
    ipcRenderer.on('pikpak:transfers-changed', listener)
    return () => ipcRenderer.removeListener('pikpak:transfers-changed', listener)
  },
  onPlayerEvent: (handler) => {
    if (typeof handler !== 'function') return () => {}
    const listener = (_event, payload) => handler(payload)
    ipcRenderer.on('pikpak:player-event', listener)
    return () => ipcRenderer.removeListener('pikpak:player-event', listener)
  },
})
