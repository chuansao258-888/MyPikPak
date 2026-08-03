'use strict'

// Builds the Phase 1 service registry wired into the IPC router. One
// AuthManager + PikPakClient pair is shared across routes. Phase 3 wires
// settings + safeStorage-backed token persistence so sessions survive restart.

const { AuthManager } = require('./api/auth-manager')
const { PikPakClient } = require('./api/pikpak-client')
const { sanitizeErrorReason } = require('./api/pikpak-api-transport')
const { TokenStore } = require('./persistence/token-store')
const { SettingsStore } = require('./persistence/settings-store')
const { appDataRoot } = require('./persistence/app-data')
const { TransferStore } = require('./persistence/transfer-store')
const { FileIndexDb } = require('./persistence/file-index-db')
const { PlaybackHistoryStore } = require('./persistence/playback-history-store')
const { SearchHistoryStore } = require('./persistence/search-history-store')
const { GlobalFileIndexer, accountScopeFromAccessToken } = require('./search/global-file-indexer')
const { TransferManager } = require('./transfers/transfer-manager')
const { normalizeDownloadConcurrency, normalizeDownloadSpeedLimit } = require('./transfers/transfer-policy')
const { UploadSelectionCoordinator } = require('./transfers/upload-selection-coordinator')
const { PlayerService } = require('./player/player-service')
const { CloudSubtitleLoader } = require('./player/cloud-subtitle-loader')
const { PlaybackHistoryObserver } = require('./player/playback-history-observer')
const { OfflineTaskService } = require('./cloud/offline-task-service')
const { CloudTaskWatcher } = require('./cloud/cloud-task-watcher')
const { DecompressService } = require('./cloud/decompress-service')
const { registerMagnetProtocol, magnetProtocolStatus } = require('../main/app-integrations')
const { sourceFolderName } = require('../main/app-integrations')
const { randomBytes } = require('node:crypto')
const path = require('node:path')
const fs = require('node:fs')
const QRCode = require('qrcode')

const SERVICE_REGISTRY_DISPOSE = Symbol('service-registry-dispose')
const SERVICE_REGISTRY_CREATE_TORRENT = Symbol('service-registry-create-torrent')
const SERVICE_REGISTRY_QUEUE_UPLOAD_SELECTION = Symbol('service-registry-queue-upload-selection')
const SERVICE_REGISTRY_QUEUE_DROPPED_UPLOAD = Symbol('service-registry-queue-dropped-upload')
const UPDATE_RELEASE_URL = 'https://api.github.com/repos/chuansao258-888/MyPikPak/releases/latest'
const UPDATE_TIMEOUT_MS = 15000

const OFFICIAL_PAGES = Object.freeze({
  billing: 'https://mypikpak.com/drive/payment',
  account: 'https://mypikpak.com/drive/account',
  security: 'https://mypikpak.com/drive/security',
  devices: 'https://mypikpak.com/drive/devices',
  userAgreement: 'https://mypikpak.com/policy/user-agreement',
  privacyPolicy: 'https://mypikpak.com/policy/privacy-policy',
  helpCenter: 'https://mypikpak.com/en-US/help-center/account/account_management',
  feedback: 'https://mypikpak.com/feedback',
  membership: 'https://mypikpak.com/drive/payment',
  redeem: 'https://mypikpak.com/drive/redeem',
  telegramBot: 'https://t.me/PikPakBot',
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

async function revealWithShell(filePath) {
  let shell
  try {
    shell = require('electron').shell
  } catch {
    throw new Error('本地文件定位不可用')
  }
  if (!shell || typeof shell.showItemInFolder !== 'function') {
    throw new Error('本地文件定位不可用')
  }
  shell.showItemInFolder(filePath)
  return { revealed: true }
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

// Production transport is Electron's net.fetch so API and transfer traffic use
// Chromium networking and the system proxy. Plain Node tests inject a stub.
let electronFetch = null
try {
  const electron = require('electron')
  if (electron && electron.net && typeof electron.net.fetch === 'function') {
    electronFetch = electron.net.fetch
  }
} catch {
  // Plain Node tests must inject transport explicitly for production wiring.
}

function buildServices(options = {}) {
  const cleanup = []
  const tokenStore = options.tokenStore || new TokenStore()
  const settings = options.settingsStore || new SettingsStore()
  const initialPreferences = typeof settings.preferences === 'function' ? settings.preferences() : {}
  const fileIndex = options.fileIndex || new FileIndexDb()
  const searchHistory = options.searchHistoryStore || new SearchHistoryStore()
  const httpFetch = options.fetch || electronFetch
  const auth = new AuthManager(tokenStore, { fetch: httpFetch })
  auth.setDeviceId(settings.deviceId())
  const captchaCoordinator = options.captchaCoordinator || null
  if (captchaCoordinator && typeof captchaCoordinator.reset === 'function') {
    auth.onSessionChanged(() => captchaCoordinator.reset())
  }
  const client = options.client || new PikPakClient(auth, tokenStore, {
    fetch: httpFetch,
    captchaCoordinator,
  })
  const globalFileIndexer = options.globalFileIndexer || new GlobalFileIndexer({
    db: fileIndex,
    client,
    auth,
  })
  const synchronizeIndexSession = () => {
    if (typeof globalFileIndexer.sessionChanged !== 'function') return
    Promise.resolve(globalFileIndexer.sessionChanged()).catch(() => {})
  }
  auth.onSessionChanged(synchronizeIndexSession)
  if (accountScopeFromAccessToken(auth.accessToken)) {
    queueMicrotask(() => {
      if (typeof globalFileIndexer.initialize === 'function') {
        Promise.resolve(globalFileIndexer.initialize()).catch(() => {})
      }
    })
  }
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
    dataTransport: options.dataTransport || httpFetch,
    requestUploadProbe: (request, requestOptions = {}) =>
      client.requestUploadProbe(request, requestOptions),
    // Lets a paused or retried download re-sign its link instead of dying on
    // the one it was queued with.
    resolveDownloadUrl: (fileId) => client.resolveFileUrl(fileId),
    getAuthEpoch: () => auth.authEpoch,
    sanitizeError: sanitizeErrorReason,
    store: options.transferStore || new TransferStore(),
    stagingDirectory: path.join(appDataRoot(), 'transfer-staging'),
    getAccountScope: () => accountScopeFromAccessToken(auth.accessToken),
    downloadSpeedLimit: initialPreferences.downloadSpeedLimit,
  })
  if (typeof transferManager.initialize === 'function') {
    try {
      Promise.resolve(transferManager.initialize(
        accountScopeFromAccessToken(auth.accessToken), auth.authEpoch
      )).catch(() => {})
    } catch {
      /* The transfers.list route reports a failed restore through bindResult. */
    }
  }
  const cloudSubtitleLoader = options.cloudSubtitleLoader || (httpFetch
    ? new CloudSubtitleLoader({
        resolveFileUrl: (fileId) => client.resolveFileUrl(fileId),
        fetch: httpFetch,
      })
    : null)
  const playerService = options.playerService || new PlayerService({
    cloudSubtitleLoader,
    hardwareAcceleration: initialPreferences.hardwareAcceleration,
  })
  const playbackHistoryStore = options.playbackHistoryStore || new PlaybackHistoryStore()
  const playbackHistory = options.playbackHistoryObserver || new PlaybackHistoryObserver({
    store: playbackHistoryStore,
    auth,
    player: playerService,
  })
  const openExternal = typeof options.openExternal === 'function' ? options.openExternal : openExternalUrl
  const revealItem = typeof options.revealInFolder === 'function' ? options.revealInFolder : revealWithShell
  if (typeof options.onTransferMessage === 'function' &&
      typeof transferManager.on === 'function' &&
      !transferManager.__pikpakNotifyWired) {
    const notify = (message) => options.onTransferMessage(message)
    transferManager.on('transferMessage', notify)
    transferManager.__pikpakNotifyWired = true
    cleanup.push(() => {
      if (typeof transferManager.off === 'function') transferManager.off('transferMessage', notify)
      else if (typeof transferManager.removeListener === 'function') {
        transferManager.removeListener('transferMessage', notify)
      }
      transferManager.__pikpakNotifyWired = false
    })
  }
  if (typeof transferManager.dispose === 'function') cleanup.push(() => transferManager.dispose())
  if (typeof options.onPlayerEvent === 'function' &&
      typeof playerService.on === 'function' &&
      !playerService.__pikpakNotifyWired) {
    playerService.on('event', options.onPlayerEvent)
    playerService.__pikpakNotifyWired = true
  }
  const markSearchStale = () => {
    try {
      if (typeof globalFileIndexer.markStale === 'function') globalFileIndexer.markStale()
    } catch {
      /* A successful cloud mutation remains successful if local index invalidation fails. */
    }
  }
  if (typeof transferManager.on === 'function') {
    const onTransferFinished = (event) => {
      if (event && event.direction === 'up') markSearchStale()
    }
    transferManager.on('transferFinished', onTransferFinished)
    cleanup.push(() => {
      if (typeof transferManager.off === 'function') {
        transferManager.off('transferFinished', onTransferFinished)
      } else if (typeof transferManager.removeListener === 'function') {
        transferManager.removeListener('transferFinished', onTransferFinished)
      }
    })
  }
  if (typeof auth.onSessionChanged === 'function' &&
      typeof transferManager.cancelUploadsOutsideEpoch === 'function') {
    cleanup.push(auth.onSessionChanged((epoch) => transferManager.cancelUploadsOutsideEpoch(epoch)))
  }
  if (typeof auth.onSessionChanged === 'function' &&
      typeof transferManager.switchAccount === 'function') {
    cleanup.push(auth.onSessionChanged((epoch) => {
      try {
        return Promise.resolve(transferManager.switchAccount(
          accountScopeFromAccessToken(auth.accessToken), epoch
        )).catch(() => {})
      } catch {
        return undefined
      }
    }))
  }
  const uploadSelectionCoordinator = options.uploadSelectionCoordinator || new UploadSelectionCoordinator({
    dialog: options.uploadDialog,
    fs: options.uploadFs,
    auth,
    client,
    transferManager,
    markSearchStale,
  })
  const offlineTasks = options.offlineTaskService || new OfflineTaskService({
    client,
    auth,
    markStale: markSearchStale,
    readPreferences: () => settings.preferences(),
  })
  const decompressService = options.decompressService || new DecompressService({ client })
  const decompressRequests = new Map()
  const watcherScopePath = path.join(appDataRoot(), 'cloud-task-watcher-seen.json')
  const cloudWatcher = options.cloudTaskWatcher || new CloudTaskWatcher({
    listTasks: () => offlineTasks.listTasks(),
    readPreferences: () => settings.preferences(),
    notify: options.onNotification,
    seenFile: watcherScopePath,
  })
  if (typeof auth.onSessionChanged === 'function') {
    cleanup.push(auth.onSessionChanged((epoch) => {
      for (const controller of decompressRequests.values()) controller.abort()
      decompressRequests.clear()
      const scope = accountScopeFromAccessToken(auth.accessToken)
      if (scope) cloudWatcher.start(scope, epoch)
      else cloudWatcher.stop()
    }))
  }
  if (accountScopeFromAccessToken(auth.accessToken)) cloudWatcher.start(accountScopeFromAccessToken(auth.accessToken), auth.authEpoch)
  cleanup.push(() => cloudWatcher.dispose())
  const mutateAndInvalidate = async (mutation) => {
    const result = await mutation()
    markSearchStale()
    return result
  }
  const resolveCloudParent = async (text, parentId) => {
    const prefs = settings.preferences()
    if (prefs.separateAppFolders !== true) return String(parentId || '')
    let source = ''
    try {
      const host = new URL(String(text || '').split(/\r?\n/)[0].trim()).hostname.toLowerCase().replace(/^www\./, '')
      source = host.split('.')[0]
      if (host.endsWith('t.me')) source = 'telegram'
      if (host.endsWith('youtube.com') || host.endsWith('youtu.be')) source = 'youtube'
      if (host.endsWith('tiktok.com')) source = 'tiktok'
      if (host.endsWith('twitter.com') || host.endsWith('x.com')) source = 'x'
    } catch {}
    const folderName = sourceFolderName(source)
    const listed = await client.listFiles(String(parentId || ''), '', {})
    const rows = listed && Array.isArray(listed.files) ? listed.files : []
    const existing = rows.find(file => file && file.kind === 'drive#folder' && file.name === folderName)
    if (existing && existing.id) return existing.id
    const created = await client.createFolder(folderName, String(parentId || ''))
    return created && created.id ? created.id : String(parentId || '')
  }
  const normalizeBatchResult = (ids, result) => {
    const requestedIds = Array.isArray(ids)
      ? [...new Set(ids.map((id) => String(id || '').trim()).filter(Boolean))]
      : []
    const failedIds = result && Array.isArray(result.failedIds)
      ? [...new Set(result.failedIds.map((id) => String(id || '').trim()).filter((id) => requestedIds.includes(id)))]
      : []
    const succeededValue = Number(result && result.succeeded)
    const succeeded = Number.isInteger(succeededValue) && succeededValue >= 0 && succeededValue <= requestedIds.length
      ? succeededValue
      : requestedIds.length - failedIds.length
    return {
      requested: requestedIds.length,
      succeeded: Math.max(0, Math.min(succeeded, requestedIds.length - failedIds.length)),
      failedIds,
    }
  }
  const mutateBatch = async (ids, mutation) => {
    const result = await mutation()
    markSearchStale()
    return normalizeBatchResult(ids, result)
  }
  const mutateStar = async (fileId, starred) => {
    const result = await client.starFile(fileId, starred)
    try {
      const patched = typeof globalFileIndexer.patchStarred === 'function' &&
        globalFileIndexer.patchStarred(fileId, starred)
      if (!patched) markSearchStale()
    } catch {
      markSearchStale()
    }
    return result
  }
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
    if (key === 'downloadConcurrency') {
      const normalized = normalizeDownloadConcurrency(value)
      if (typeof transferManager.setDownloadConcurrency === 'function') {
        transferManager.setDownloadConcurrency(normalized)
      }
      if (typeof options.applyRuntimePreference === 'function') {
        options.applyRuntimePreference(key, normalized)
      }
      return
    }
    if (key === 'magnetHandler' || key === 'preventSleepDuringTransfer' || key === 'clipboardMagnetDetect') {
      if (typeof options.applyRuntimePreference === 'function') options.applyRuntimePreference(key, !!value)
      return
    }
    if (key === 'downloadSpeedLimit') {
      const normalized = normalizeDownloadSpeedLimit(value)
      if (typeof transferManager.setDownloadSpeedLimit === 'function') transferManager.setDownloadSpeedLimit(normalized)
      if (typeof options.applyRuntimePreference === 'function') options.applyRuntimePreference(key, normalized)
      return
    }
    if (key !== 'autoStart' && key !== 'theme') return
    if (typeof options.applyRuntimePreference === 'function') {
      options.applyRuntimePreference(key, value)
      return
    }
    try {
      const electron = require('electron')
      if (key === 'autoStart' && electron && electron.app && typeof electron.app.setLoginItemSettings === 'function') {
        electron.app.setLoginItemSettings({ openAtLogin: !!value })
      }
      if (key === 'theme' && electron && electron.nativeTheme) {
        const themeSource = ['dark', 'light', 'system'].includes(value) ? value : 'dark'
        electron.nativeTheme.themeSource = themeSource
        const background = electron.nativeTheme.shouldUseDarkColors ? '#17181b' : '#f3f4f6'
        if (electron.BrowserWindow && typeof electron.BrowserWindow.getAllWindows === 'function') {
          for (const win of electron.BrowserWindow.getAllWindows()) {
            if (win && !win.isDestroyed() && typeof win.setBackgroundColor === 'function') {
              win.setBackgroundColor(background)
            }
          }
        }
      }
    } catch {
      /* Plain Node tests and unsupported runtimes still persist the preference. */
    }
  }

  const notificationStates = new Map()
  const notificationSink = typeof options.onNotification === 'function' ? options.onNotification : () => {}
  const notificationName = (value) => {
    const parts = String(value || '未命名文件').replace(/[\r\n]+/g, ' ').split(/[\\/]+/)
    return (parts[parts.length - 1] || '未命名文件').slice(0, 160)
  }
  const notifyTransfer = (key, snapshot, result) => {
    if (!snapshot || !key) return
    let preferences = {}
    try { preferences = settings.preferences() || {} } catch { return }
    if (preferences[key] !== true) return
    const name = notificationName(snapshot.name)
    const outcome = result === 'failed' ? '失败' : '完成'
    try {
      notificationSink({
        key,
        title: `PikPak · ${outcome}`,
        body: `${name}：${outcome}`,
      })
    } catch {
      /* Desktop notification failures never change transfer outcome. */
    }
  }
  if (typeof transferManager.on === 'function') {
    const onNotificationFinished = (event) => {
      const snapshot = event && event.id && typeof transferManager.snapshot === 'function'
        ? transferManager.snapshot(event.id)
        : null
      const direction = event && event.direction
      notifyTransfer(direction === 'up' ? 'notifyUploadComplete' : 'notifyDownloadComplete', snapshot, 'finished')
    }
    const onNotificationChanged = (_row, snapshot) => {
      if (!snapshot || !snapshot.id) return
      const previous = notificationStates.get(snapshot.id)
      notificationStates.set(snapshot.id, snapshot.state)
      if (snapshot.state === 'failed' && previous !== 'failed') {
        notifyTransfer(snapshot.direction === 'up' ? 'notifyUploadFail' : 'notifyDownloadFail', snapshot, 'failed')
      }
    }
    const onNotificationReset = () => notificationStates.clear()
    transferManager.on('transferFinished', onNotificationFinished)
    transferManager.on('entryChanged', onNotificationChanged)
    transferManager.on('entriesReset', onNotificationReset)
    cleanup.push(() => {
      for (const [event, handler] of [
        ['transferFinished', onNotificationFinished],
        ['entryChanged', onNotificationChanged],
        ['entriesReset', onNotificationReset],
      ]) {
        if (typeof transferManager.off === 'function') transferManager.off(event, handler)
        else if (typeof transferManager.removeListener === 'function') transferManager.removeListener(event, handler)
      }
    })
  }
  if (initialPreferences && Object.prototype.hasOwnProperty.call(initialPreferences, 'theme')) {
    applyRuntimePreference('theme', initialPreferences.theme)
  }
  applyRuntimePreference('downloadConcurrency', initialPreferences.downloadConcurrency)
  if (initialPreferences.downloadSpeedLimit && initialPreferences.downloadSpeedLimit !== 'none') {
    applyRuntimePreference('downloadSpeedLimit', initialPreferences.downloadSpeedLimit)
  }
  if (Object.prototype.hasOwnProperty.call(initialPreferences, 'magnetHandler')) {
    applyRuntimePreference('magnetHandler', initialPreferences.magnetHandler)
  }
  if (Object.prototype.hasOwnProperty.call(initialPreferences, 'preventSleepDuringTransfer')) {
    applyRuntimePreference('preventSleepDuringTransfer', initialPreferences.preventSleepDuringTransfer)
  }
  if (Object.prototype.hasOwnProperty.call(initialPreferences, 'clipboardMagnetDetect')) {
    applyRuntimePreference('clipboardMagnetDetect', initialPreferences.clipboardMagnetDetect)
  }

  const registry = {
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
        if (typeof globalFileIndexer.clearCurrentAccount === 'function') {
          await globalFileIndexer.clearCurrentAccount()
        }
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
      listFiles: bindResult(async (parentId, pageToken, options = {}) => {
        const page = await client.listFiles(parentId, pageToken, options)
        try {
          fileIndex.upsert(parentId || '', page.files || [], !pageToken)
        } catch {
          /* Cache failures should not hide a successful network list. */
        }
        return page
      }),
      listTrash: bindResult((pageToken) => client.listTrash(pageToken)),
      getFileDetail: bindResult((fileId) => client.getFileDetail(fileId)),
      createFolder: bindResult((name, parentId) => mutateAndInvalidate(() => client.createFolder(name, parentId))),
      renameFile: bindResult((fileId, name) => mutateAndInvalidate(() => client.renameFile(fileId, name))),
      moveFile: bindResult((fileId, toParentId) => mutateAndInvalidate(() => client.moveFile(fileId, toParentId))),
      copyFile: bindResult((fileId, toParentId) => mutateAndInvalidate(() => client.copyFile(fileId, toParentId))),
      starFile: bindResult((fileId, starred) => mutateStar(fileId, starred)),
      trashFile: bindResult((fileId) => mutateAndInvalidate(() => client.trashFile(fileId))),
      restoreFiles: bindResult((ids) => mutateAndInvalidate(() => client.restoreFiles(ids))),
      deleteFiles: bindResult((ids) => mutateAndInvalidate(() => client.deleteFiles(ids))),
      batchMove: bindResult((ids, toParentId) => mutateBatch(ids, () => client.batchMove(ids, toParentId))),
      batchCopy: bindResult((ids, toParentId) => mutateBatch(ids, () => client.batchCopy(ids, toParentId))),
      batchStar: bindResult((ids, starred) => mutateBatch(ids, () => client.batchStar(ids, starred))),
      batchTrash: bindResult((ids) => mutateBatch(ids, () => client.batchTrash(ids))),
      batchUntrash: bindResult((ids) => mutateBatch(ids, () => client.batchUntrash(ids))),
      batchDelete: bindResult((ids) => mutateBatch(ids, () => client.batchDelete(ids))),
      shareCreate: bindResult((fileIds, passCode, expireDays) => client.shareCreate(fileIds, passCode, expireDays)),
      phraseQuery: bindResult((shareCode) => client.phraseQuery(shareCode)),
      phraseCreate: bindResult((fileIds, expireDays) => client.phraseCreate(fileIds, expireDays)),
      shareList: bindResult(() => client.shareList()),
      shareBatchDelete: bindResult((ids) => client.shareBatchDelete(ids)),
      shareUpdate: bindResult((shareId, passCode) => client.shareUpdate(shareId, passCode)),
      shareGet: bindResult((shareId, passCode, pageToken) => client.shareGet(shareId, passCode, pageToken)),
      shareSave: bindResult((shareId, passCode, fileIds, destId) =>
        mutateAndInvalidate(() => client.shareSave(shareId, passCode, fileIds, destId))),
      loadAccountInfo: bindResult(() => client.loadAccountInfo()),
      resolveFileUrl: bindResult((fileId) => client.resolveFileUrl(fileId)),
      getMedias: bindResult((fileId) => client.getMedias(fileId)),
      refreshMedias: bindResult((fileId) => client.refreshMedias(fileId)),
    },
    cloud: {
      createLinks: bindResult(async (text, parentId) => {
        const result = await offlineTasks.createLinks(text, await resolveCloudParent(text, parentId))
        if (result && result.succeeded > 0) cloudWatcher.wake()
        return result
      }),
      listTasks: bindResult(() => offlineTasks.listTasks()),
      listActiveTasks: bindResult(() => offlineTasks.listActiveTasks()),
      deleteTask: bindResult((taskId, options) =>
        // This is a destructive opt-in crossing the renderer/Main boundary.
        // Truthy values such as the string "false" must never widen it.
        offlineTasks.deleteTask(taskId, { deleteFiles: !!(options && options.deleteCloudFile === true) })),
      clearTasks: bindResult(() => offlineTasks.clearTasks()),
      decompressList: bindResult((fileId, entryPath) => client.decompressList(fileId, entryPath)),
      decompressStart: bindResult((fileId, indexes, destParentId) => client.decompressStart(fileId, indexes, destParentId)),
      decompressProgress: bindResult(async (taskId, requestId) => {
        const id = String(requestId || randomBytes(12).toString('hex'))
        const controller = new AbortController()
        decompressRequests.set(id, controller)
        try { return await decompressService.poll(taskId, { signal: controller.signal }) } finally { decompressRequests.delete(id) }
      }),
      decompressCancel: bindResult((requestId) => { const controller = decompressRequests.get(String(requestId || '')); if (controller) controller.abort(); return { cancelled: !!controller } }),
    },
    search: {
      status: bindResult(() => globalFileIndexer.status()),
      rebuild: bindResult(() => globalFileIndexer.rebuild()),
      cancel: bindResult(() => globalFileIndexer.cancel()),
      query: bindResult((keywords, limit, offset) => globalFileIndexer.query(keywords, limit, offset)),
      recent: bindResult((limit, offset) => globalFileIndexer.recent(limit, offset)),
      starred: bindResult((limit, offset) => globalFileIndexer.starred(limit, offset)),
      server: bindResult((keyword, filters, pageToken, options = {}) => client.searchFiles(keyword, filters || {}, pageToken || '', options)),
      history: bindResult(async () => { const scope = accountScopeFromAccessToken(auth.accessToken); return scope ? searchHistory.list(scope) : [] }),
      addHistory: bindResult(async (keyword) => { const scope = accountScopeFromAccessToken(auth.accessToken); return scope ? searchHistory.add(scope, keyword) : [] }),
      clearHistory: bindResult(async () => { const scope = accountScopeFromAccessToken(auth.accessToken); return scope ? searchHistory.clear(scope) : { cleared: true } }),
    },
    history: {
      list: bindResult(() => playbackHistory.list()),
      clear: bindResult(() => playbackHistory.clear()),
    },
    transfers: {
      list: bindResult(async () => {
        if (typeof transferManager.ready === 'function') await transferManager.ready()
        return typeof transferManager.snapshotEnvelope === 'function'
          ? transferManager.snapshotEnvelope()
          : { kind: 'snapshot', revision: 0, entries: transferManager.listSnapshots() }
      }),
      pickDownloadDirectory: bindResult(() => pickPath('directory')),
      downloadUrl: bindResult((fileId, name, url) => {
        // Renderer callers can queue only a single cloud file name. Folder
        // relative paths are constructed by the Main-owned coordinator below.
        const id = transferManager.downloadUrl(fileId, name, url)
        if (!id) throw new Error('download could not be queued')
        return { id }
      }),
      downloadFolder: bindResult(async (folderId, folderName) => {
        const failedPaths = []
        let queued = 0
        const rootName = String(folderName || '未命名文件夹')
        const pending = [{ id: String(folderId || ''), relativePath: rootName }]
        while (pending.length) {
          const current = pending.pop()
          if (!current.id) {
            failedPaths.push(current.relativePath)
            continue
          }
          let token = ''
          const seenTokens = new Set()
          do {
            if (seenTokens.has(token)) {
              failedPaths.push(current.relativePath)
              break
            }
            seenTokens.add(token)
            let page
            try {
              page = await client.listFiles(current.id, token)
            } catch {
              failedPaths.push(current.relativePath)
              break
            }
            if (!page || page.ok === false || !Array.isArray(page.files)) {
              failedPaths.push(current.relativePath)
              break
            }
            const files = page.files
            for (const file of files) {
              const childPath = `${current.relativePath}/${String(file.name || '未命名')}`
              if (file.kind === 'drive#folder') {
                pending.push({ id: String(file.id || ''), relativePath: childPath })
                continue
              }
              let directUrl
              try {
                directUrl = await client.resolveFileUrl(file.id)
              } catch {
                failedPaths.push(childPath)
                continue
              }
              const url = typeof directUrl === 'string' ? directUrl : directUrl && directUrl.url
              const id = transferManager.downloadUrl(file.id, file.name, url, childPath)
              if (!id) failedPaths.push(childPath)
              else queued += 1
            }
            token = String(page && page.nextPageToken || '')
          } while (token)
        }
        return { queued, failedPaths, failedCount: failedPaths.length }
      }),
      revealInFolder: bindResult(async (id) => {
        if (typeof transferManager.localPathForReveal !== 'function') {
          throw new Error('本地文件定位不可用')
        }
        const filePath = transferManager.localPathForReveal(id)
        if (!filePath || !fs.existsSync(filePath)) throw new Error('本地文件不存在或已被移动')
        await revealItem(filePath)
        return { revealed: true }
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
      clearFinished: bindResult(() => transferManager.clearFinished()),
      // Takes a transfer id only. The path it deletes is resolved inside the
      // manager from that entry, so the renderer never sends or receives one.
      remove: bindResult(async (id, options) => {
        if (typeof transferManager.removeEntry !== 'function') {
          throw new Error('transfer record could not be removed')
        }
        const result = await transferManager.removeEntry(id, {
          // As above, only the literal boolean true authorizes a local unlink.
          deleteLocalFile: !!(options && options.deleteLocalFile === true),
        })
        if (!result || !result.removed) {
          throw new Error(result && result.reason === 'transfer did not stop in time'
            ? result.reason
            : 'transfer record could not be removed')
        }
        return {
          removed: true,
          localFileDeleted: !!result.localFileDeleted,
          localFileError: String(result.localFileError || ''),
        }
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
        cacheSize: typeof fileIndex.cacheStats === 'function'
          ? fileIndex.cacheStats()
          : { indexBytes: 0, thumbnailBytes: 0, totalBytes: 0 },
        version: appVersion(),
      })),
      set: bindResult((key, value) => {
        const preferences = typeof settings.setPreference === 'function'
          ? settings.setPreference(key, value)
          : {}
        if (preferences && Object.prototype.hasOwnProperty.call(preferences, key)) {
          applyRuntimePreference(key, preferences[key])
        }
        return { preferences }
      }),
      setMany: bindResult((patch) => {
        const updates = patch && typeof patch === 'object' ? patch : {}
        const preferences = typeof settings.setPreferences === 'function'
          ? settings.setPreferences(updates)
          : {}
        for (const key of Object.keys(updates)) {
          if (preferences && Object.prototype.hasOwnProperty.call(preferences, key)) {
            applyRuntimePreference(key, preferences[key])
          }
        }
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
        return {
          cacheSize: typeof fileIndex.cacheStats === 'function'
            ? fileIndex.cacheStats()
            : { indexBytes: 0, thumbnailBytes: 0, totalBytes: 0 },
        }
      }),
      checkUpdate: bindResult(() => checkUpdate(httpFetch)),
      openOfficialPage: bindResult(async (pageKey) => {
        const url = OFFICIAL_PAGES[pageKey]
        if (!url) throw new Error('unknown official page')
        await openExternal(url)
        return { page: pageKey, url }
      }),
    },
    app: {
      magnetHandlerStatus: bindResult(() => {
        const electron = require('electron')
        return { isDefault: magnetProtocolStatus(electron.app) }
      }),
      setMagnetHandler: bindResult((enabled) => {
        const electron = require('electron')
        return { isDefault: registerMagnetProtocol(electron.app, !!enabled) }
      }),
      openDefaultAppsSettings: bindResult(async () => {
        await openExternal('ms-settings:defaultapps')
        return { opened: true }
      }),
    },
    player: {
      available: bindResult(() => playerService.available()),
      start: bindResult((url, meta) => playerService.start(url, meta || {})),
      restart: bindResult((url, meta) => playerService.restart(url, meta || {})),
      stop: bindResult(() => playerService.stop()),
      snapshot: bindResult(() => playerService.snapshot()),
      setPaused: bindResult((paused) => playerService.setPaused(paused)),
      seek: bindResult((seconds) => playerService.seek(seconds)),
      setVolume: bindResult((volume) => playerService.setVolume(volume)),
      setSpeed: bindResult((speed) => playerService.setSpeed(speed)),
      loadSubtitle: bindResult((filePath) => playerService.loadSubtitle(filePath)),
      loadCloudSubtitle: bindResult((subtitleFileId, subtitleName, expectedMediaFileId) =>
        playerService.loadCloudSubtitle(subtitleFileId, subtitleName, expectedMediaFileId)),
      setSubtitleVisibility: bindResult((visible) => playerService.setSubtitleVisibility(visible)),
      openExternal: bindResult(async (playerId) => {
        const allowed = new Set(['mpv', 'vlc'])
        if (!allowed.has(String(playerId || ''))) throw new Error('external player is unsupported')
        const current = playerService.snapshot().current
        if (!current || !current.fileId) throw new Error('no active media')
        const url = await client.resolveFileUrl(current.fileId)
        await openExternal(url)
        return { opened: true, playerId: String(playerId) }
      }),
      setSubtitlePosition: bindResult((position) => playerService.setSubtitlePosition(position)),
      setSubtitleScale: bindResult((scale) => playerService.setSubtitleScale(scale)),
      audioTracks: bindResult(() => playerService.audioTracks()),
      setAudioTrack: bindResult((trackId) => playerService.setAudioTrack(trackId)),
      setAudioDelay: bindResult((delay) => playerService.setAudioDelay(delay)),
      setHardwareAcceleration: bindResult((enabled) => playerService.setHardwareAcceleration(enabled)),
      renderFrame: bindResult(() => playerService.renderFrame()),
      probeSharedFrameBuffer: bindResult((buffer) => playerService.probeSharedFrameBuffer(buffer)),
    },
  }
  Object.defineProperty(registry, SERVICE_REGISTRY_DISPOSE, { value: async () => {
    for (const dispose of cleanup.splice(0)) {
      try { await dispose() } catch {}
    }
    if (playerService && typeof playerService.dispose === 'function') await playerService.dispose()
  } })
  Object.defineProperty(registry, SERVICE_REGISTRY_CREATE_TORRENT, {
    value: bindResult((magnet, parentId) => offlineTasks.createTorrentMagnet(magnet, parentId)),
  })
  Object.defineProperty(registry, SERVICE_REGISTRY_QUEUE_UPLOAD_SELECTION, {
    value: (kind, parentId, context) => uploadSelectionCoordinator.queue(kind, parentId, context),
  })
  return registry
}

async function disposeServiceRegistry(registry) {
  if (!registry || typeof registry[SERVICE_REGISTRY_DISPOSE] !== 'function') return
  await registry[SERVICE_REGISTRY_DISPOSE]()
}

function checkUpdate(fetchImpl) {
  if (typeof fetchImpl !== 'function') {
    const error = new Error('更新检查不可用')
    error.code = 'update_fetch_unavailable'
    return Promise.reject(error)
  }
  return Promise.resolve().then(async () => {
    let response
    const controller = typeof AbortController === 'function' ? new AbortController() : null
    let timer = null
    const timeoutError = new Error('更新检查失败：请求超时')
    timeoutError.code = 'update_timeout'
    try {
      const request = fetchImpl(UPDATE_RELEASE_URL, {
        method: 'GET',
        headers: { Accept: 'application/vnd.github+json', 'User-Agent': 'MyPikPak' },
        ...(controller ? { signal: controller.signal } : {}),
      })
      const timeout = new Promise((_, reject) => {
        timer = setTimeout(() => {
          if (controller) controller.abort()
          reject(timeoutError)
        }, UPDATE_TIMEOUT_MS)
      })
      response = await Promise.race([request, timeout])
    } catch (caught) {
      if (caught === timeoutError || (caught && caught.code === 'update_timeout') || (controller && controller.signal.aborted)) {
        throw timeoutError
      }
      const error = new Error('更新检查失败：网络不可用')
      error.code = 'update_network'
      throw error
    } finally {
      if (timer !== null) clearTimeout(timer)
    }
    if (!response || !response.ok) {
      const status = Number(response && response.status) || 0
      const error = new Error(status === 429 ? '更新检查失败：请求过于频繁' : `更新检查失败：HTTP ${status || '未知'}`)
      error.code = status === 429 ? 'update_rate_limited' : `update_http_${status || 'unknown'}`
      throw error
    }
    let payload
    try { payload = await response.json() } catch {
      const error = new Error('更新检查失败：响应格式无效')
      error.code = 'update_response_malformed'
      throw error
    }
    const latest = String(payload && payload.tag_name || '').trim()
    const releaseUrl = String(payload && (payload.html_url || payload.url) || '').trim()
    if (!latest || !/^https:\/\/(?:www\.)?github\.com\/chuansao258-888\/MyPikPak\/releases\//i.test(releaseUrl)) {
      const error = new Error('更新检查失败：响应缺少发布信息')
      error.code = 'update_response_malformed'
      throw error
    }
    const current = appVersion()
    return { current, latest, releaseUrl, upToDate: compareVersions(current, latest) >= 0 }
  })
  Object.defineProperty(registry, SERVICE_REGISTRY_QUEUE_DROPPED_UPLOAD, {
    value: (paths, parentId, context) => uploadSelectionCoordinator.queuePaths(paths, parentId, context),
  })
}

function compareVersions(left, right) {
  const parse = (value) => String(value || '').replace(/^v/i, '').split('.').map((part) => {
    const match = String(part).match(/^\d+/)
    return match ? Number(match[0]) : 0
  })
  const a = parse(left)
  const b = parse(right)
  for (let index = 0; index < Math.max(a.length, b.length); index += 1) {
    const delta = (a[index] || 0) - (b[index] || 0)
    if (delta) return delta
  }
  return 0
}

function appVersion() {
  try {
    return require('../package.json').version || '0.0.0'
  } catch {
    return '0.0.0'
  }
}

module.exports = {
  buildServices,
  bindResult,
  disposeServiceRegistry,
  OFFICIAL_PAGES,
  SERVICE_REGISTRY_CREATE_TORRENT,
  SERVICE_REGISTRY_QUEUE_UPLOAD_SELECTION,
  SERVICE_REGISTRY_QUEUE_DROPPED_UPLOAD,
  UPDATE_RELEASE_URL,
  checkUpdate,
}
