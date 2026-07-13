const { BrowserWindow, dialog, ipcMain, screen, session } = require('electron')
const path = require('node:path')
const { buildServices } = require('../services')
const { sanitizeErrorReason } = require('../services/api/pikpak-api-transport')
const { CaptchaCoordinator } = require('./captcha-coordinator')

let services = null

const MAIN_ONLY_AUTH_METHODS = new Set([
  'startGoogleLogin',
  'completeGoogleLogin',
  'startProviderLogin',
  'completeProviderLogin',
  'cancelProviderLogin',
])
const MAIN_ONLY_PLAYER_METHODS = new Set(['loadSubtitle'])

function getServices() {
  if (!services) {
    const captchaCoordinator = new CaptchaCoordinator({
      BrowserWindow,
      parentWindow: () => BrowserWindow.getFocusedWindow(),
    })
    services = buildServices({
      captchaCoordinator,
      clearOAuthSession: async () => {
        if (!session || typeof session.fromPartition !== 'function') return
        const oauthSession = session.fromPartition('pikpak-oauth')
        if (oauthSession && typeof oauthSession.clearStorageData === 'function') {
          await oauthSession.clearStorageData()
        }
        if (oauthSession && typeof oauthSession.clearCache === 'function') {
          await oauthSession.clearCache()
        }
      },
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
    return runProviderLogin(getServices(), BrowserWindow.fromWebContents(event.sender), 'google')
  })
  ipcMain.handle('pikpak:provider-login', async (event, methodKey) => {
    return runProviderLogin(getServices(), BrowserWindow.fromWebContents(event.sender), methodKey)
  })
  ipcMain.handle('pikpak:open-media-viewer', async (event, file, playlist) => {
    return openMediaViewer(BrowserWindow.fromWebContents(event.sender), file, playlist)
  })
  ipcMain.handle('pikpak:resize-media-viewer', async (event, size) => {
    return resizeMediaViewer(BrowserWindow.fromWebContents(event.sender), size)
  })
  ipcMain.handle('pikpak:load-subtitle', async (event) => {
    return loadSubtitleFromDialog(
      BrowserWindow.fromWebContents(event.sender),
      dialog,
      getServices()
    )
  })
  ipcMain.handle('pikpak:set-media-viewer-always-on-top', async (event, enabled) => {
    return setMediaViewerAlwaysOnTop(BrowserWindow.fromWebContents(event.sender), enabled)
  })
}

// Pure dispatch decision extracted so it can be unit-tested without Electron.
// Known async route -> its resolved value; unknown route or thrown error ->
// { ok: false, reason }. Every renderer call funnels through this shape.
async function dispatch(services, moduleName, methodName, args) {
  if (moduleName === 'auth' && MAIN_ONLY_AUTH_METHODS.has(methodName)) {
    return { ok: false, reason: `unknown route ${moduleName}.${methodName}` }
  }
  if (moduleName === 'player' && MAIN_ONLY_PLAYER_METHODS.has(methodName)) {
    return { ok: false, reason: `unknown route ${moduleName}.${methodName}` }
  }
  const service = services[moduleName]
  const fn = service && service[methodName]
  if (typeof fn !== 'function') {
    return { ok: false, reason: `unknown route ${moduleName}.${methodName}` }
  }
  try {
    return await fn(...args)
  } catch (err) {
    const result = { ok: false, reason: sanitizeErrorReason(err && err.message ? err.message : String(err)) }
    if (err && err.code) result.code = err.code
    return result
  }
}

async function runProviderLogin(services, parentWindow, methodKey, WindowClass = BrowserWindow) {
  const started = await services.auth.startProviderLogin(methodKey)
  if (!started || !started.ok) return started
  const value = started.value || {}
  if (!value.uri) {
    await services.auth.cancelProviderLogin(value.attemptId)
    return { ok: false, reason: 'provider/uri response missing uri' }
  }
  if (!isHttpsNavigation(value.uri)) {
    await services.auth.cancelProviderLogin(value.attemptId)
    return { ok: false, reason: 'provider login URI is invalid', code: 'oauth_invalid_uri' }
  }

  return new Promise((resolve) => {
    let settled = false
    let completionStarted = false
    const win = new WindowClass({
      width: 520,
      height: 740,
      minWidth: 420,
      minHeight: 560,
      title: value.title || 'PikPak Login',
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
    const cancelAndFinish = (result) => {
      Promise.resolve(services.auth.cancelProviderLogin(value.attemptId)).finally(() => finish(result))
    }
    const complete = (url, event) => {
      if (!isOAuthRedirect(url, value.redirectUri)) return false
      if (event && typeof event.preventDefault === 'function') event.preventDefault()
      if (completionStarted) return true
      completionStarted = true
      services.auth.completeProviderLogin(url, value.attemptId)
        .then((result) => {
          if (result && result.ok) finish(result)
          else cancelAndFinish(result || { ok: false, reason: 'provider login failed' })
        })
        .catch((err) => {
          const result = { ok: false, reason: sanitizeErrorReason(err && err.message ? err.message : String(err)) }
          if (err && err.code) result.code = err.code
          cancelAndFinish(result)
        })
      return true
    }

    const inspectNavigation = (event, url) => {
      if (complete(url, event)) return true
      if (isHttpsNavigation(url)) return false
      if (event && typeof event.preventDefault === 'function') event.preventDefault()
      cancelAndFinish({
        ok: false,
        reason: 'provider navigation was blocked',
        code: 'oauth_navigation_blocked',
      })
      return true
    }

    win.webContents.on('will-redirect', inspectNavigation)
    win.webContents.on('will-navigate', inspectNavigation)
    win.webContents.on('did-navigate', (_event, url) => inspectNavigation(null, url))
    win.webContents.setWindowOpenHandler(({ url }) => {
      if (complete(url)) return { action: 'deny' }
      if (isHttpsNavigation(url)) {
        win.loadURL(url).catch(() => cancelAndFinish({ ok: false, reason: 'provider navigation failed' }))
      } else {
        cancelAndFinish({
          ok: false,
          reason: 'provider navigation was blocked',
          code: 'oauth_navigation_blocked',
        })
      }
      return { action: 'deny' }
    })
    win.on('closed', () => {
      if (settled || completionStarted) return
      Promise.resolve(services.auth.cancelProviderLogin(value.attemptId))
        .finally(() => finish({ ok: false, reason: 'provider login cancelled', code: 'oauth_cancelled' }))
    })
    win.loadURL(value.uri).catch(() => cancelAndFinish({ ok: false, reason: 'provider login page failed to load' }))
  })
}

async function openMediaViewer(parentWindow, file, playlist, WindowClass = BrowserWindow) {
  const payload = mediaViewerPayload(file, playlist)
  if (!payload) return { ok: false, reason: 'unsupported media file' }
  const win = new WindowClass({
    width: payload.mediaType === 'video' ? 1180 : 980,
    height: payload.mediaType === 'video' ? 720 : 760,
    minWidth: payload.mediaType === 'video' ? 640 : 180,
    minHeight: payload.mediaType === 'video' ? 420 : 140,
    title: payload.name || 'PikPak Viewer',
    titleBarStyle: 'hidden',
    titleBarOverlay: {
      color: '#000000',
      symbolColor: '#ffffff',
      height: 48,
    },
    parent: parentWindow || undefined,
    backgroundColor: '#08090c',
    webPreferences: {
      preload: path.join(__dirname, '..', 'preload', 'index.js'),
      contextIsolation: true,
      nodeIntegration: false,
      sandbox: true,
    },
  })
  win._pikpakMediaViewer = true
  win.webContents.setWindowOpenHandler(() => ({ action: 'deny' }))
  win.on('closed', () => {
    if (payload.mediaType === 'video') {
      dispatch(getServices(), 'player', 'stop', []).catch(() => {})
    }
  })
  await win.loadURL(mediaViewerUrl(payload))
  return { ok: true, value: { mediaType: payload.mediaType } }
}

function isMediaViewerWindow(win) {
  return !!(win && !win.isDestroyed() && win._pikpakMediaViewer === true)
}

async function loadSubtitleFromDialog(win, dialogApi, serviceRegistry) {
  if (!isMediaViewerWindow(win)) {
    return { ok: false, reason: 'media viewer window unavailable' }
  }
  if (!dialogApi || typeof dialogApi.showOpenDialog !== 'function') {
    return { ok: false, reason: 'subtitle picker is unavailable' }
  }
  let result
  try {
    result = await dialogApi.showOpenDialog({
      title: '打开本地字幕',
      properties: ['openFile'],
      filters: [{ name: '字幕文件', extensions: ['srt', 'ass', 'ssa', 'vtt'] }],
    })
  } catch {
    return { ok: false, reason: 'subtitle picker failed' }
  }
  if (!result || result.canceled || !Array.isArray(result.filePaths) || !result.filePaths.length) {
    return { ok: true, value: { cancelled: true } }
  }
  const filePath = String(result.filePaths[0] || '')
  if (!/\.(srt|ass|ssa|vtt)$/i.test(filePath)) {
    return { ok: false, reason: 'unsupported subtitle format' }
  }
  const loaded = await serviceRegistry.player.loadSubtitle(filePath)
  if (loaded && loaded.ok === false) {
    return {
      ...loaded,
      reason: String(loaded.reason || 'subtitle could not be loaded').split(filePath).join('subtitle file'),
    }
  }
  return loaded
}

function setMediaViewerAlwaysOnTop(win, enabled) {
  if (!isMediaViewerWindow(win)) return { ok: false, reason: 'media viewer window unavailable' }
  try {
    win.setAlwaysOnTop(!!enabled)
    return { ok: true, value: { enabled: !!win.isAlwaysOnTop() } }
  } catch {
    return { ok: false, reason: 'could not change always-on-top state' }
  }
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

function isHttpsNavigation(url) {
  try {
    const protocol = new URL(url).protocol
    return protocol === 'https:'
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
  loadSubtitleFromDialog,
  isMediaViewerWindow,
  setMediaViewerAlwaysOnTop,
  isOAuthRedirect,
  isHttpsNavigation,
}
