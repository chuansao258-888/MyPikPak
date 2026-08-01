const { BrowserWindow, clipboard, dialog, ipcMain, screen, session } = require('electron')
const path = require('node:path')
const fs = require('node:fs')
const { randomUUID } = require('node:crypto')
const {
  buildServices,
  disposeServiceRegistry,
  SERVICE_REGISTRY_CREATE_TORRENT,
  SERVICE_REGISTRY_QUEUE_UPLOAD_SELECTION,
  SERVICE_REGISTRY_QUEUE_DROPPED_UPLOAD,
} = require('../services')
const { sanitizeErrorReason } = require('../services/api/pikpak-api-transport')
const { torrentToMagnet, MAX_TORRENT_BYTES } = require('../services/cloud/torrent-magnet')
const { validateCloudSubtitleRequest } = require('../services/player/cloud-subtitle-loader')
const { CaptchaCoordinator } = require('./captcha-coordinator')
const { normalizePlayerWindowSize } = require('./app-integrations')

let services = null
let disposePromise = null
let runtimeOptions = {}
const droppedUploadTokens = new WeakMap()

const MAIN_ONLY_AUTH_METHODS = new Set([
  'startGoogleLogin',
  'completeGoogleLogin',
  'startProviderLogin',
  'completeProviderLogin',
  'cancelProviderLogin',
])
const MAIN_ONLY_PLAYER_METHODS = new Set(['loadSubtitle', 'loadCloudSubtitle'])
const MAIN_ONLY_TRANSFER_METHODS = new Set(['pickUploadFile', 'uploadFile'])

function getServices() {
  if (!services) {
    const captchaCoordinator = new CaptchaCoordinator({
      BrowserWindow,
      parentWindow: () => BrowserWindow.getFocusedWindow(),
    })
    services = buildServices({
      captchaCoordinator,
      uploadDialog: dialog,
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
      onTransferMessage: (message) => {
        if (typeof runtimeOptions.onTransferMessage === 'function') runtimeOptions.onTransferMessage(message)
        broadcastTransferMessage(BrowserWindow.getAllWindows(), message)
      },
      onNotification: runtimeOptions.onNotification,
      applyRuntimePreference: runtimeOptions.applyRuntimePreference,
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
function registerIpc(options = {}) {
  runtimeOptions = options || {}
  const mediaPlayerOwner = createMediaPlayerOwnerTracker()
  ipcMain.handle('pikpak:invoke', async (event, moduleName, methodName, ...args) => {
    const result = await dispatch(getServices(), moduleName, methodName, args)
    mediaPlayerOwner.observe(BrowserWindow.fromWebContents(event.sender), moduleName, methodName, result)
    return result
  })
  ipcMain.handle('pikpak:google-login', async (event) => {
    return runProviderLogin(getServices(), BrowserWindow.fromWebContents(event.sender), 'google')
  })
  ipcMain.handle('pikpak:provider-login', async (event, methodKey) => {
    return runProviderLogin(getServices(), BrowserWindow.fromWebContents(event.sender), methodKey)
  })
  ipcMain.handle('pikpak:open-media-viewer', async (event, file, playlist) => {
    return openMediaViewer(
      BrowserWindow.fromWebContents(event.sender),
      file,
      playlist,
      BrowserWindow,
      (win) => {
        if (mediaPlayerOwner.release(win)) {
          dispatch(getServices(), 'player', 'stop', []).catch(() => {})
        }
      }
    )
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
  ipcMain.handle('pikpak:load-cloud-subtitle', async (event, subtitleFileId, subtitleName, expectedMediaFileId) => {
    return loadCloudSubtitleFromDrive(
      BrowserWindow.fromWebContents(event.sender),
      getServices(),
      subtitleFileId,
      subtitleName,
      expectedMediaFileId
    )
  })
  ipcMain.handle('pikpak:set-media-viewer-always-on-top', async (event, enabled) => {
    return setMediaViewerAlwaysOnTop(BrowserWindow.fromWebContents(event.sender), enabled)
  })
  ipcMain.handle('pikpak:create-cloud-task-from-torrent', async (event, parentId) => {
    return createCloudTaskFromTorrent(
      BrowserWindow.fromWebContents(event.sender),
      dialog,
      getServices(),
      parentId
    )
  })
  ipcMain.handle('pikpak:queue-upload-selection', async (event, kind, parentId) => {
    return queueUploadSelectionFromDialog(
      event,
      kind,
      parentId,
      getServices(),
      (sender) => BrowserWindow.fromWebContents(sender)
    )
  })
  ipcMain.handle('pikpak:prepare-dropped-upload', async (event, paths) => {
    const safePaths = Array.isArray(paths) ? paths.map(value => String(value || '')).filter(Boolean) : []
    if (!safePaths.length || safePaths.length > 10000) return ''
    const token = randomUUID()
    droppedUploadTokens.set(event.sender, { token, paths: safePaths })
    return token
  })
  ipcMain.handle('pikpak:queue-dropped-upload', async (event, token, parentId) => {
    const service = getServices()[SERVICE_REGISTRY_QUEUE_DROPPED_UPLOAD]
    if (typeof service !== 'function') return { ok: false, reason: 'upload selection is unavailable' }
    const pending = droppedUploadTokens.get(event.sender)
    droppedUploadTokens.delete(event.sender)
    if (!pending || pending.token !== String(token || '')) return { ok: false, reason: 'dropped upload token invalid' }
    const safePaths = pending.paths
    return service(safePaths, parentId, { sender: event && event.sender })
  })
  ipcMain.handle('pikpak:consume-incoming-intents', async () => {
    return typeof runtimeOptions.consumeIncomingIntents === 'function'
      ? { ok: true, value: runtimeOptions.consumeIncomingIntents() }
      : { ok: true, value: [] }
  })
  ipcMain.handle('pikpak:write-clipboard', async (_event, text) => {
    const value = String(text || '')
    if (value.length > 20000) return { ok: false, reason: 'clipboard text is too long' }
    try { clipboard.writeText(value); return { ok: true } } catch { return { ok: false, reason: 'clipboard unavailable' } }
  })
}

function broadcastTransferMessage(windows, message) {
  for (const win of Array.isArray(windows) ? windows : []) {
    if (win && !win.isDestroyed()) win.webContents.send('pikpak:transfer-message', message)
  }
}

function createMediaPlayerOwnerTracker() {
  let owner = null
  return {
    observe(win, moduleName, methodName, result) {
      if (!isMediaViewerWindow(win) || moduleName !== 'player' || !result || result.ok !== true) return
      if (methodName === 'start' || methodName === 'restart') owner = win
      else if (methodName === 'stop' && owner === win) owner = null
    },
    release(win) {
      if (!win || owner !== win) return false
      owner = null
      return true
    },
  }
}

function disposeServices() {
  if (disposePromise) return disposePromise
  const current = services
  // Keep the disposed registry installed until process exit. Electron emits
  // before-quit before closing windows, and a later viewer `closed` callback
  // must not recreate the entire service graph while shutdown is in progress.
  disposePromise = Promise.resolve()
    .then(() => disposeServiceRegistry(current))
    .catch(() => {})
  return disposePromise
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
  if (moduleName === 'transfers' && MAIN_ONLY_TRANSFER_METHODS.has(methodName)) {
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

async function openMediaViewer(parentWindow, file, playlist, WindowClass = BrowserWindow, onClosed = null) {
  const payload = mediaViewerPayload(file, playlist)
  if (!payload) return { ok: false, reason: 'unsupported media file' }
  let preference = 'default'
  try { preference = new (require('../services/persistence/settings-store').SettingsStore)().preferences().playerWindowSize } catch {}
  const preferredSize = normalizePlayerWindowSize(preference)
  let workArea = null
  try { workArea = screen.getDisplayMatching(parentWindow && parentWindow.getBounds ? parentWindow.getBounds() : {}).workAreaSize } catch {}
  const boundedSize = mediaViewerResizeBounds(preferredSize, workArea || preferredSize)
  const win = new WindowClass({
    width: boundedSize.width,
    height: boundedSize.height,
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
    if (typeof onClosed === 'function') {
      try { onClosed(win) } catch {}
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

async function loadCloudSubtitleFromDrive(win, serviceRegistry, subtitleFileId, subtitleName, expectedMediaFileId) {
  if (!isMediaViewerWindow(win)) {
    return { ok: false, reason: 'media viewer window unavailable' }
  }
  let request
  try {
    request = validateCloudSubtitleRequest(subtitleFileId, subtitleName, expectedMediaFileId)
  } catch (error) {
    return {
      ok: false,
      reason: sanitizeErrorReason(error && error.message ? error.message : 'cloud subtitle request is invalid'),
      ...(error && error.code ? { code: error.code } : {}),
    }
  }
  if (!serviceRegistry || !serviceRegistry.player || typeof serviceRegistry.player.loadCloudSubtitle !== 'function') {
    return { ok: false, reason: 'cloud subtitle loading is unavailable', code: 'cloud_subtitle_unavailable' }
  }
  try {
    return await serviceRegistry.player.loadCloudSubtitle(
      request.subtitleFileId,
      request.subtitleName,
      request.expectedMediaFileId
    )
  } catch (error) {
    return {
      ok: false,
      reason: sanitizeErrorReason(error && error.message ? error.message : 'cloud subtitle could not be loaded'),
      ...(error && error.code ? { code: error.code } : {}),
    }
  }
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

async function createCloudTaskFromTorrent(parentWindow, dialogApi, serviceRegistry, parentId = '', fsApi = fs.promises) {
  if (!dialogApi || typeof dialogApi.showOpenDialog !== 'function') {
    return { ok: false, reason: 'Torrent picker is unavailable', code: 'torrent_picker_unavailable' }
  }
  let selection
  try {
    selection = await dialogApi.showOpenDialog(parentWindow || undefined, {
      title: '通过 Torrent 创建',
      properties: ['openFile'],
      filters: [{ name: 'Torrent 文件', extensions: ['torrent'] }],
    })
  } catch {
    return { ok: false, reason: 'Torrent picker failed', code: 'torrent_picker_failed' }
  }
  if (!selection || selection.canceled || !Array.isArray(selection.filePaths) || !selection.filePaths.length) {
    return { ok: true, value: { cancelled: true } }
  }

  const filePath = String(selection.filePaths[0] || '')
  if (!/\.torrent$/i.test(filePath)) {
    return { ok: false, reason: 'Selected file is not a Torrent file', code: 'torrent_extension_invalid' }
  }
  try {
    const stat = await fsApi.stat(filePath)
    if (!stat || !stat.isFile()) {
      return { ok: false, reason: 'Selected Torrent is not a file', code: 'torrent_not_file' }
    }
    if (stat.size > MAX_TORRENT_BYTES) {
      return { ok: false, reason: 'Torrent file exceeds 4 MiB', code: 'torrent_too_large' }
    }
    const content = await fsApi.readFile(filePath)
    if (content.length > MAX_TORRENT_BYTES) {
      return { ok: false, reason: 'Torrent file exceeds 4 MiB', code: 'torrent_too_large' }
    }
    const magnet = torrentToMagnet(content)
    const create = serviceRegistry && serviceRegistry[SERVICE_REGISTRY_CREATE_TORRENT]
    if (typeof create !== 'function') {
      return { ok: false, reason: 'Torrent creation is unavailable', code: 'torrent_create_unavailable' }
    }
    return await create(magnet, String(parentId || '').trim())
  } catch (error) {
    return {
      ok: false,
      reason: sanitizeErrorReason(error && error.message, 'Torrent could not be processed'),
      ...(error && error.code ? { code: error.code } : {}),
    }
  }
}

async function queueUploadSelectionFromDialog(event, kind, parentId, serviceRegistry, parentWindowForSender = () => null) {
  const sender = event && event.sender
  if (!sender || typeof sender.isDestroyed === 'function' && sender.isDestroyed()) {
    return { ok: false, reason: 'upload window is unavailable', code: 'upload_sender_destroyed' }
  }
  const queue = serviceRegistry && serviceRegistry[SERVICE_REGISTRY_QUEUE_UPLOAD_SELECTION]
  if (typeof queue !== 'function') {
    return { ok: false, reason: 'upload selection is unavailable', code: 'upload_selection_unavailable' }
  }
  let parentWindow = null
  try { parentWindow = parentWindowForSender(sender) } catch {}
  try {
    return await queue(kind, parentId, { sender, parentWindow })
  } catch (error) {
    return {
      ok: false,
      reason: sanitizeErrorReason(error && error.message, 'upload selection failed'),
      ...(error && error.code ? { code: error.code } : {}),
    }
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
  broadcastTransferMessage,
  disposeServices,
  dispatch,
  createMediaPlayerOwnerTracker,
  runProviderLogin,
  openMediaViewer,
  resizeMediaViewer,
  mediaViewerResizeBounds,
  mediaViewerPayload,
  mediaViewerUrl,
  loadSubtitleFromDialog,
  loadCloudSubtitleFromDrive,
  isMediaViewerWindow,
  setMediaViewerAlwaysOnTop,
  createCloudTaskFromTorrent,
  queueUploadSelectionFromDialog,
  isOAuthRedirect,
  isHttpsNavigation,
}
