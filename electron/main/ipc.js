const { BrowserWindow, ipcMain, screen } = require('electron')
const path = require('node:path')
const { buildServices } = require('../services')

let services = null

function getServices() {
  if (!services) {
    services = buildServices({
      onTransfersChanged: (snapshots) => {
        for (const win of BrowserWindow.getAllWindows()) {
          if (!win.isDestroyed()) win.webContents.send('pikpak:transfers-changed', snapshots)
        }
      },
      onPlayerEvent: (event) => {
        for (const win of BrowserWindow.getAllWindows()) {
          if (!win.isDestroyed()) win.webContents.send('pikpak:player-event', event)
        }
      },
    })
  }
  return services
}

// Generic RPC router: renderer invokes (module, method, ...args) and always
// gets a structured { ok, ... } response. Unknown routes and thrown errors
// are normalized here so the renderer never sees a raw rejection.
function registerIpc() {
  ipcMain.handle('pikpak:invoke', async (_event, moduleName, methodName, ...args) => {
    return dispatch(getServices(), moduleName, methodName, args)
  })
  ipcMain.handle('pikpak:google-login', async (event) => {
    return runProviderLogin(getServices(), BrowserWindow.fromWebContents(event.sender), 'google.com')
  })
  ipcMain.handle('pikpak:provider-login', async (event, providerId) => {
    return runProviderLogin(getServices(), BrowserWindow.fromWebContents(event.sender), providerId)
  })
  ipcMain.handle('pikpak:open-media-viewer', async (event, file, playlist) => {
    return openMediaViewer(BrowserWindow.fromWebContents(event.sender), file, playlist)
  })
  ipcMain.handle('pikpak:resize-media-viewer', async (event, size) => {
    return resizeMediaViewer(BrowserWindow.fromWebContents(event.sender), size)
  })
}

// Pure dispatch decision extracted so it can be unit-tested without Electron.
// Known async route -> its resolved value; unknown route or thrown error ->
// { ok: false, reason }. Every renderer call funnels through this shape.
async function dispatch(services, moduleName, methodName, args) {
  const service = services[moduleName]
  const fn = service && service[methodName]
  if (typeof fn !== 'function') {
    return { ok: false, reason: `unknown route ${moduleName}.${methodName}` }
  }
  try {
    return await fn(...args)
  } catch (err) {
    return { ok: false, reason: err && err.message ? err.message : String(err) }
  }
}

async function runProviderLogin(services, parentWindow, providerId) {
  const started = await services.auth.startProviderLogin(providerId)
  if (!started || !started.ok) return started
  const value = started.value || {}
  if (!value.uri) return { ok: false, reason: 'provider/uri response missing uri' }

  return new Promise((resolve) => {
    let settled = false
    const win = new BrowserWindow({
      width: 520,
      height: 740,
      minWidth: 420,
      minHeight: 560,
      title: providerLoginTitle(providerId),
      parent: parentWindow || undefined,
      modal: !!parentWindow,
      backgroundColor: '#ffffff',
      webPreferences: {
        contextIsolation: true,
        nodeIntegration: false,
        sandbox: true,
        // Isolate the OAuth window from the app session so stale cookies/cache
        // from a previous account can't break the provider login page load
        // (ERR_FAILED when loading accounts.google.com after logout).
        partition: 'pikpak-oauth',
      },
    })

    const finish = (result) => {
      if (settled) return
      settled = true
      if (!win.isDestroyed()) win.close()
      resolve(result)
    }
    const complete = (url, event) => {
      if (!isOAuthRedirect(url, value.redirectUri)) return false
      if (event && typeof event.preventDefault === 'function') event.preventDefault()
      services.auth.completeProviderLogin(url)
        .then(finish)
        .catch((err) => finish({ ok: false, reason: err && err.message ? err.message : String(err) }))
      return true
    }

    win.webContents.on('will-redirect', (event, url) => complete(url, event))
    win.webContents.on('will-navigate', (event, url) => complete(url, event))
    win.webContents.on('did-navigate', (_event, url) => complete(url))
    win.webContents.setWindowOpenHandler(({ url }) => {
      if (complete(url)) return { action: 'deny' }
      if (isHttpNavigation(url)) {
        win.loadURL(url).catch((err) => finish({ ok: false, reason: err && err.message ? err.message : String(err) }))
      }
      return { action: 'deny' }
    })
    win.on('closed', () => finish({ ok: false, reason: 'Google login cancelled' }))
    win.loadURL(value.uri).catch((err) => finish({ ok: false, reason: err && err.message ? err.message : String(err) }))
  })
}

async function openMediaViewer(parentWindow, file, playlist) {
  const payload = mediaViewerPayload(file, playlist)
  if (!payload) return { ok: false, reason: 'unsupported media file' }
  const win = new BrowserWindow({
    width: payload.mediaType === 'video' ? 1180 : 980,
    height: payload.mediaType === 'video' ? 720 : 760,
    minWidth: payload.mediaType === 'video' ? 640 : 180,
    minHeight: payload.mediaType === 'video' ? 420 : 140,
    title: payload.name || 'PikPak Viewer',
    parent: parentWindow || undefined,
    backgroundColor: '#08090c',
    webPreferences: {
      preload: path.join(__dirname, '..', 'preload', 'index.js'),
      contextIsolation: true,
      nodeIntegration: false,
      sandbox: true,
    },
  })
  win.webContents.setWindowOpenHandler(() => ({ action: 'deny' }))
  win.on('closed', () => {
    if (payload.mediaType === 'video') {
      dispatch(getServices(), 'player', 'stop', []).catch(() => {})
    }
  })
  await win.loadURL(mediaViewerUrl(payload))
  return { ok: true, value: { mediaType: payload.mediaType } }
}

async function resizeMediaViewer(win, size) {
  if (!win || win.isDestroyed()) return { ok: false, reason: 'media viewer window unavailable' }
  const display = screen.getDisplayMatching(win.getBounds())
  const bounds = mediaViewerResizeBounds(size, display && display.workAreaSize)
  if (!bounds) return { ok: false, reason: 'invalid media viewer size' }
  win.setContentSize(bounds.width, bounds.height)
  win.center()
  return { ok: true, value: bounds }
}

function mediaViewerResizeBounds(size, workAreaSize = {}) {
  const sourceWidth = Math.round(Number(size && size.width) || 0)
  const sourceHeight = Math.round(Number(size && size.height) || 0)
  if (sourceWidth <= 0 || sourceHeight <= 0) return null
  const maxWidth = Math.max(180, Math.round(Number(workAreaSize.width) || sourceWidth) - 32)
  const maxHeight = Math.max(140, Math.round(Number(workAreaSize.height) || sourceHeight) - 32)
  const width = Math.max(180, Math.min(sourceWidth, maxWidth))
  const height = Math.max(140, Math.min(sourceHeight, maxHeight))
  return {
    width,
    height,
    clamped: width !== sourceWidth || height !== sourceHeight,
  }
}

function mediaViewerPayload(file, playlist = []) {
  const current = mediaViewerItemPayload(file)
  if (!current) return null
  const items = Array.isArray(playlist)
    ? playlist.map(mediaViewerItemPayload).filter(Boolean)
    : []
  if (!items.some((item) => item.id === current.id)) items.unshift(current)
  const seen = new Set()
  const uniqueItems = items.filter((item) => {
    if (seen.has(item.id)) return false
    seen.add(item.id)
    return true
  })
  const index = Math.max(0, uniqueItems.findIndex((item) => item.id === current.id))
  return {
    ...current,
    index,
    playlist: uniqueItems,
  }
}

function mediaViewerItemPayload(file) {
  if (!file || typeof file !== 'object') return null
  const id = String(file.id || '').trim()
  const name = String(file.name || '').trim() || 'PikPak media'
  const mimeType = String(file.mimeType || file.mime || '').trim().toLowerCase()
  const mediaType = mediaTypeFor(name, mimeType)
  if (!id || !mediaType) return null
  return {
    id,
    name,
    mimeType,
    mediaType,
    size: Number(file.size || 0) || 0,
    duration: Number(file.duration || file.durationSec || 0) || 0,
    thumbnailUrl: String(file.thumbnailUrl || file.iconLink || '').trim(),
  }
}

function mediaTypeFor(name, mimeType) {
  if (mimeType.startsWith('image/')) return 'image'
  if (mimeType.startsWith('video/')) return 'video'
  const lower = String(name || '').toLowerCase()
  if (/\.(avif|bmp|gif|heic|heif|jpe?g|png|svg|tiff?|webp)$/.test(lower)) return 'image'
  if (/\.(3gp|avi|flv|m2ts|m4v|mkv|mov|mp4|mpe?g|ogm|ogv|rmvb?|ts|webm|wmv)$/.test(lower)) return 'video'
  return ''
}

function mediaViewerUrl(payload) {
  return `pikpak://app/media-viewer.html?media=${encodeURIComponent(JSON.stringify(payload))}`
}

function providerLoginTitle(providerId) {
  if (providerId && providerId.startsWith('apple')) return 'Apple Login'
  if (providerId && providerId.startsWith('facebook')) return 'Facebook Login'
  return 'Google Login'
}

function isOAuthRedirect(url, redirectUri) {
  if (!url || !redirectUri) return false
  try {
    const current = new URL(url)
    const target = new URL(redirectUri)
    return current.origin === target.origin && current.pathname === target.pathname
  } catch {
    return false
  }
}

function isHttpNavigation(url) {
  try {
    const protocol = new URL(url).protocol
    return protocol === 'http:' || protocol === 'https:'
  } catch {
    return false
  }
}

module.exports = {
  registerIpc,
  dispatch,
  runProviderLogin,
  openMediaViewer,
  resizeMediaViewer,
  mediaViewerResizeBounds,
  mediaViewerPayload,
  mediaViewerUrl,
  providerLoginTitle,
  isOAuthRedirect,
  isHttpNavigation,
}
