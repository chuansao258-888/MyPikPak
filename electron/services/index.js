'use strict'

// Builds the Phase 1 service registry wired into the IPC router. One
// AuthManager + PikPakClient pair is shared across routes. Phase 3 wires
// settings + safeStorage-backed token persistence so sessions survive restart.

const { AuthManager } = require('./api/auth-manager')
const { PikPakClient } = require('./api/pikpak-client')
const { sanitizeErrorReason } = require('./api/pikpak-api-transport')
const { TokenStore } = require('./persistence/token-store')
const { SettingsStore } = require('./persistence/settings-store')
const { FileIndexDb } = require('./persistence/file-index-db')
const { TransferManager } = require('./transfers/transfer-manager')
const { PlayerService } = require('./player/player-service')
const { randomBytes } = require('node:crypto')
const QRCode = require('qrcode')

const OFFICIAL_PAGES = Object.freeze({
  billing: 'https://mypikpak.com/drive/payment',
  account: 'https://mypikpak.com/drive/account',
  security: 'https://mypikpak.com/drive/security',
  devices: 'https://mypikpak.com/drive/devices',
  userAgreement: 'https://mypikpak.com/policy/user-agreement',
  privacyPolicy: 'https://mypikpak.com/policy/privacy-policy',
  helpCenter: 'https://mypikpak.com/en-US/help-center/account/account_management',
})

async function pickPath(kind) {
  let dialog
  try {
    dialog = require('electron').dialog
  } catch {
    throw new Error('file picker is not available')
  }
  if (!dialog || typeof dialog.showOpenDialog !== 'function') {
    throw new Error('file picker is not available')
  }
  const properties = kind === 'directory' ? ['openDirectory', 'createDirectory'] : ['openFile']
  const result = await dialog.showOpenDialog({ properties })
  if (!result || result.canceled || !result.filePaths || !result.filePaths.length) return ''
  return result.filePaths[0]
}

async function openExternalUrl(url) {
  let shell
  try {
    shell = require('electron').shell
  } catch {
    throw new Error('external browser is not available')
  }
  if (!shell || typeof shell.openExternal !== 'function') {
    throw new Error('external browser is not available')
  }
  await shell.openExternal(url)
}

// Wrap a service method so it always returns { ok, ... } and never throws into
// the renderer. Captcha-required login is surfaced as { ok:false, code } so the
// UI can drive the shield/captcha flow.
function bindResult(fn) {
  return async (...args) => {
    try {
      const value = await fn(...args)
      return { ok: true, value }
    } catch (err) {
      const out = {
        ok: false,
        reason: sanitizeErrorReason(err && err.message ? err.message : String(err)),
      }
      if (err && err.code) out.code = err.code
      return out
    }
  }
}

// Default HTTP transport: Electron's net.fetch when running inside Electron
// (honors system proxy / Chromium networking), else Node's global fetch
// (unit tests run under plain Node with a stubbed fetch).
let defaultFetch = globalThis.fetch
try {
  // `require('electron')` is only resolvable inside the Electron main process.
  const electron = require('electron')
  if (electron && electron.net && typeof electron.net.fetch === 'function') {
    defaultFetch = electron.net.fetch
  }
} catch {
  // plain Node (tests) — keep globalThis.fetch
}

function buildServices(options = {}) {
  const tokenStore = options.tokenStore || new TokenStore()
  const settings = options.settingsStore || new SettingsStore()
  const fileIndex = options.fileIndex || new FileIndexDb()
  // HTTP transport. In production we inject Electron's net.fetch (Chromium
  // stack, honors the system proxy — Node's undici fetch ignores it, which
  // silently 404s/times out for anyone reaching PikPak via proxy). When no
  // fetch is injected (tests), pass null so the clients fall back to
  // globalThis.fetch at call time, letting tests stub global.fetch freely.
  const httpFetch = options.fetch || (defaultFetch && defaultFetch !== globalThis.fetch ? defaultFetch : null)
  const auth = new AuthManager(tokenStore, { fetch: httpFetch })
  auth.setDeviceId(settings.deviceId())
  const captchaCoordinator = options.captchaCoordinator || null
  if (captchaCoordinator && typeof captchaCoordinator.reset === 'function') {
    auth.onSessionChanged(() => captchaCoordinator.reset())
  }
  const client = new PikPakClient(auth, tokenStore, {
    fetch: httpFetch,
    captchaCoordinator,
  })
  const qrEncode = typeof options.qrEncode === 'function'
    ? options.qrEncode
    : (text) => QRCode.toDataURL(text, { margin: 1, width: 224 })
  let qrAttempt = null
  let qrGeneration = 0
  const invalidateQrAttempt = () => {
    qrGeneration += 1
    qrAttempt = null
  }
  auth.onSessionChanged(() => invalidateQrAttempt())
  const qrError = (message, code) => {
    const error = new Error(message)
    error.code = code
    return error
  }
  const transferManager = options.transferManager || new TransferManager({
    downloadDirectory: typeof settings.downloadPath === 'function' ? settings.downloadPath() : '',
    requestCustomizer: (request) => {
      request.headers = auth.applyAuth(request.headers || {})
    },
  })
  const playerService = options.playerService || new PlayerService()
  const openExternal = typeof options.openExternal === 'function' ? options.openExternal : openExternalUrl
  if (typeof options.onTransfersChanged === 'function' &&
      typeof transferManager.on === 'function' &&
      typeof transferManager.listSnapshots === 'function' &&
      !transferManager.__pikpakNotifyWired) {
    const notify = () => options.onTransfersChanged(transferManager.listSnapshots())
    transferManager.on('entryAdded', notify)
    transferManager.on('entryChanged', notify)
    transferManager.on('activeCountChanged', notify)
    transferManager.__pikpakNotifyWired = true
  }
  if (typeof options.onPlayerEvent === 'function' &&
      typeof playerService.on === 'function' &&
      !playerService.__pikpakNotifyWired) {
    playerService.on('event', options.onPlayerEvent)
    playerService.__pikpakNotifyWired = true
  }
  client.setFileSearchProvider((keywords, limit, offset, error) => {
    try {
      return fileIndex.searchByName(keywords, limit, offset)
    } catch (err) {
      error.value = err && err.message ? err.message : String(err)
      return []
    }
  })
  const localAuthStatus = () => {
    const signedIn = auth.hasValidAccessToken()
    const hasRefreshToken = !!(auth.tokens && auth.tokens.refresh)
    return {
      signedIn,
      hasRefreshToken,
      canResume: signedIn || (hasRefreshToken && !auth.isRefreshExpired()),
    }
  }
  const applyRuntimePreference = (key, value) => {
    if (key !== 'autoStart') return
    try {
      const electron = require('electron')
      if (electron && electron.app && typeof electron.app.setLoginItemSettings === 'function') {
        electron.app.setLoginItemSettings({ openAtLogin: !!value })
      }
    } catch {
      /* Plain Node tests and unsupported runtimes still persist the preference. */
    }
  }

  return {
    auth: {
      status: bindResult(async () => localAuthStatus()),
      login: bindResult(async (user, pass) => {
        await client.login(user, pass)
        return { signedIn: true }
      }),
      logout: bindResult(async () => {
        client.clearOAuthAttempts()
        invalidateQrAttempt()
        auth.logout()
        if (typeof options.clearOAuthSession === 'function') await options.clearOAuthSession()
        return { signedIn: false }
      }),
      startGoogleLogin: bindResult(() => client.startGoogleLogin()),
      startProviderLogin: bindResult((methodKey) => client.startProviderLogin(methodKey)),
      completeGoogleLogin: bindResult((redirectUrl, attemptId) => client.completeGoogleLogin(redirectUrl, attemptId)),
      completeProviderLogin: bindResult((redirectUrl, attemptId) => client.completeProviderLogin(redirectUrl, attemptId)),
      cancelProviderLogin: bindResult((attemptId) => ({ cancelled: client.cancelProviderLogin(attemptId) })),
      startQrLogin: bindResult(async () => {
        const generation = ++qrGeneration
        qrAttempt = null
        const expectedEpoch = auth.authEpoch
        const qr = await client.startQrLogin(expectedEpoch)
        const qrText = qr.shortUriComplete || qr.verificationUriComplete || qr.verificationUrl
        const attemptId = randomBytes(16).toString('hex')
        const expiresIn = Math.max(1, Number(qr.expiresIn || 300))
        const interval = Math.max(1, Number(qr.interval || 2))
        const qrDataUrl = await qrEncode(qrText)
        if (expectedEpoch !== auth.authEpoch) {
          throw qrError('auth session changed', 'auth_session_changed')
        }
        if (generation !== qrGeneration) {
          throw qrError('QR login attempt changed', 'qr_attempt_changed')
        }
        qrAttempt = {
          attemptId,
          deviceCode: qr.deviceCode,
          expiresAt: Date.now() + expiresIn * 1000,
          authEpoch: expectedEpoch,
          interval,
        }
        return {
          attemptId,
          userCode: qr.userCode,
          expiresIn,
          interval,
          qrDataUrl,
        }
      }),
      pollQrLogin: bindResult(async (attemptId) => {
        const attempt = qrAttempt
        if (!attempt || attempt.attemptId !== attemptId || Date.now() >= attempt.expiresAt) {
          if (attempt && attempt.attemptId === attemptId) invalidateQrAttempt()
          throw qrError('QR login attempt expired', 'qr_attempt_expired')
        }
        try {
          const result = await client.pollQrLogin(attempt.deviceCode, attempt.authEpoch, () => {
            if (qrAttempt !== attempt) {
              throw qrError('QR login attempt changed', 'qr_attempt_changed')
            }
            if (Date.now() >= attempt.expiresAt) {
              invalidateQrAttempt()
              throw qrError('QR login attempt expired', 'qr_attempt_expired')
            }
          })
          if (result.signedIn) {
            if (qrAttempt === attempt) invalidateQrAttempt()
            return result
          }
          if (qrAttempt !== attempt) {
            throw qrError('QR login attempt changed', 'qr_attempt_changed')
          }
          if (result.pending) {
            return { ...result, interval: result.slowDown ? attempt.interval * 2 : attempt.interval }
          }
          invalidateQrAttempt()
          return result
        } catch (error) {
          if (qrAttempt === attempt) invalidateQrAttempt()
          throw error
        }
      }),
      cancelQrLogin: bindResult(async (attemptId) => {
        if (!qrAttempt || qrAttempt.attemptId !== attemptId) return { cancelled: false }
        invalidateQrAttempt()
        return { cancelled: true }
      }),
    },
    client: {
      listFiles: bindResult(async (parentId, pageToken) => {
        const page = await client.listFiles(parentId, pageToken)
        try {
          fileIndex.upsert(parentId || '', page.files || [], !pageToken)
        } catch {
          /* Cache failures should not hide a successful network list. */
        }
        return page
      }),
      listTrash: bindResult((pageToken) => client.listTrash(pageToken)),
      search: bindResult((keywords, limit, offset) => client.search(keywords, limit, offset)),
      createFolder: bindResult((name, parentId) => client.createFolder(name, parentId)),
      renameFile: bindResult((fileId, name) => client.renameFile(fileId, name)),
      moveFile: bindResult((fileId, toParentId) => client.moveFile(fileId, toParentId)),
      copyFile: bindResult((fileId, toParentId) => client.copyFile(fileId, toParentId)),
      starFile: bindResult((fileId, starred) => client.starFile(fileId, starred)),
      trashFile: bindResult((fileId) => client.trashFile(fileId)),
      restoreFiles: bindResult((ids) => client.restoreFiles(ids)),
      deleteFiles: bindResult((ids) => client.deleteFiles(ids)),
      offlineAdd: bindResult((url, parentId) => client.offlineAdd(url, parentId)),
      listTasks: bindResult(() => client.listTasks()),
      deleteTask: bindResult((taskId) => client.deleteTask(taskId)),
      clearTasks: bindResult(() => client.clearTasks()),
      shareCreate: bindResult((fileIds, passCode, expireDays) => client.shareCreate(fileIds, passCode, expireDays)),
      shareList: bindResult(() => client.shareList()),
      shareBatchDelete: bindResult((ids) => client.shareBatchDelete(ids)),
      shareGet: bindResult((shareId, passCode) => client.shareGet(shareId, passCode)),
      shareSave: bindResult((shareId, passCode, fileIds, destId) => client.shareSave(shareId, passCode, fileIds, destId)),
      loadAccountInfo: bindResult(() => client.loadAccountInfo()),
      resolveFileUrl: bindResult((fileId) => client.resolveFileUrl(fileId)),
      getMedias: bindResult((fileId) => client.getMedias(fileId)),
      refreshMedias: bindResult((fileId) => client.refreshMedias(fileId)),
    },
    transfers: {
      list: bindResult(() => transferManager.listSnapshots()),
      pickUploadFile: bindResult(() => pickPath('file')),
      pickDownloadDirectory: bindResult(() => pickPath('directory')),
      downloadUrl: bindResult((fileId, name, url) => {
        const id = transferManager.downloadUrl(fileId, name, url)
        if (!id) throw new Error('download could not be queued')
        return { id }
      }),
      uploadFile: bindResult((filePathOrUrl, parentId) => {
        const id = transferManager.uploadFile(filePathOrUrl, parentId)
        if (!id) throw new Error('upload could not be queued')
        return { id }
      }),
      pause: bindResult((id) => {
        transferManager.pause(id)
        return transferManager.snapshot(id)
      }),
      resume: bindResult((id) => {
        transferManager.resume(id)
        return transferManager.snapshot(id)
      }),
      cancel: bindResult((id) => {
        transferManager.cancel(id)
        return transferManager.snapshot(id)
      }),
      setDownloadDirectory: bindResult((dirPath) => {
        if (typeof settings.setDownloadPath === 'function') settings.setDownloadPath(dirPath || '')
        transferManager.setDownloadDirectory(dirPath || '')
        const downloadPath = typeof settings.downloadPath === 'function' ? settings.downloadPath() : (dirPath || '')
        return { downloadPath }
      }),
    },
    settings: {
      get: bindResult(() => ({
        preferences: typeof settings.preferences === 'function' ? settings.preferences() : {},
        downloadPath: typeof settings.downloadPath === 'function' ? settings.downloadPath() : '',
        cacheBytes: 0,
        version: appVersion(),
      })),
      set: bindResult((key, value) => {
        applyRuntimePreference(key, value)
        const preferences = typeof settings.setPreference === 'function'
          ? settings.setPreference(key, value)
          : {}
        return { preferences }
      }),
      setMany: bindResult((patch) => {
        const updates = patch && typeof patch === 'object' ? patch : {}
        for (const [key, value] of Object.entries(updates)) applyRuntimePreference(key, value)
        const preferences = typeof settings.setPreferences === 'function'
          ? settings.setPreferences(updates)
          : {}
        return { preferences }
      }),
      chooseDownloadDirectory: bindResult(async () => {
        const dirPath = await pickPath('directory')
        if (!dirPath) {
          return { downloadPath: typeof settings.downloadPath === 'function' ? settings.downloadPath() : '' }
        }
        if (typeof settings.setDownloadPath === 'function') settings.setDownloadPath(dirPath)
        transferManager.setDownloadDirectory(dirPath)
        return { downloadPath: typeof settings.downloadPath === 'function' ? settings.downloadPath() : dirPath }
      }),
      clearCache: bindResult(() => {
        if (fileIndex && typeof fileIndex.clear === 'function') fileIndex.clear()
        return { cacheBytes: 0 }
      }),
      openOfficialPage: bindResult(async (pageKey) => {
        const url = OFFICIAL_PAGES[pageKey]
        if (!url) throw new Error('unknown official page')
        await openExternal(url)
        return { page: pageKey, url }
      }),
    },
    player: {
      available: bindResult(() => playerService.available()),
      start: bindResult((url, meta) => playerService.start(url, meta || {})),
      stop: bindResult(() => playerService.stop()),
      snapshot: bindResult(() => playerService.snapshot()),
      setPaused: bindResult((paused) => playerService.setPaused(paused)),
      seek: bindResult((seconds) => playerService.seek(seconds)),
      setVolume: bindResult((volume) => playerService.setVolume(volume)),
      setSpeed: bindResult((speed) => playerService.setSpeed(speed)),
      renderFrame: bindResult(() => playerService.renderFrame()),
      probeSharedFrameBuffer: bindResult((buffer) => playerService.probeSharedFrameBuffer(buffer)),
    },
  }
}

function appVersion() {
  try {
    return require('../package.json').version || '0.0.0'
  } catch {
    return '0.0.0'
  }
}

module.exports = { buildServices, bindResult, OFFICIAL_PAGES }
