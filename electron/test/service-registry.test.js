const test = require('node:test')
const assert = require('node:assert')
const { EventEmitter } = require('node:events')
const { buildServices, bindResult, OFFICIAL_PAGES } = require('../services')
const { MemoryTokenStore } = require('../services/persistence/memory-token-store')

function buildTestServices() {
  const fileIndex = {
    indexed: [],
    searchByName: () => [],
    upsert(parentId, files, replaceParent) {
      this.indexed.push({ parentId, files, replaceParent })
    },
  }
  return buildServices({
    tokenStore: new MemoryTokenStore(),
    settingsStore: { deviceId: () => 'wdi10.abcdef0123456789abcdef0123456789' },
    fileIndex,
    transferManager: {
      listSnapshots: () => [],
      downloadUrl: () => '',
      uploadFile: () => '',
      pause: () => {},
      resume: () => {},
      cancel: () => {},
      snapshot: () => ({}),
      setDownloadDirectory: () => {},
    },
    playerService: {
      available: () => true,
      start: () => ({ active: true }),
      stop: () => ({ active: false }),
      snapshot: () => ({ active: false }),
      setPaused: () => ({ paused: true }),
      seek: () => ({ position: 1 }),
      setVolume: () => ({ volume: 10 }),
      setSpeed: () => ({ speed: 1.5 }),
      renderFrame: () => ({ width: 1, height: 1, format: 'rgb0', pixels: Buffer.alloc(4) }),
      probeSharedFrameBuffer: (buffer) => ({ supported: buffer instanceof SharedArrayBuffer }),
    },
  })
}

test('service registry exposes the Phase 1 auth and client IPC surface', () => {
  const services = buildTestServices()
  assert.strictEqual(typeof services.auth.login, 'function')
  assert.strictEqual(typeof services.auth.status, 'function')
  assert.strictEqual(typeof services.auth.startGoogleLogin, 'function')
  assert.strictEqual(typeof services.auth.completeGoogleLogin, 'function')
  assert.strictEqual(typeof services.auth.startProviderLogin, 'function')
  assert.strictEqual(typeof services.auth.completeProviderLogin, 'function')
  assert.strictEqual(typeof services.auth.startQrLogin, 'function')
  assert.strictEqual(typeof services.auth.pollQrLogin, 'function')

  const clientMethods = [
    'listFiles',
    'listTrash',
    'search',
    'createFolder',
    'renameFile',
    'moveFile',
    'copyFile',
    'starFile',
    'trashFile',
    'restoreFiles',
    'deleteFiles',
    'offlineAdd',
    'listTasks',
    'deleteTask',
    'clearTasks',
    'shareCreate',
    'shareList',
    'shareBatchDelete',
    'shareGet',
    'shareSave',
    'loadAccountInfo',
    'resolveFileUrl',
    'getMedias',
    'refreshMedias',
  ]
  for (const method of clientMethods) {
    assert.strictEqual(typeof services.client[method], 'function', method)
  }
  for (const method of ['list', 'pickUploadFile', 'pickDownloadDirectory', 'downloadUrl', 'uploadFile', 'pause', 'resume', 'cancel', 'setDownloadDirectory']) {
    assert.strictEqual(typeof services.transfers[method], 'function', method)
  }
  for (const method of ['available', 'start', 'stop', 'snapshot', 'setPaused', 'seek', 'setVolume', 'setSpeed', 'renderFrame', 'probeSharedFrameBuffer']) {
    assert.strictEqual(typeof services.player[method], 'function', method)
  }
})

test('bindResult converts success and thrown errors into renderer-safe objects', async () => {
  const ok = await bindResult(async (value) => ({ value }))('x')
  assert.deepStrictEqual(ok, { ok: true, value: { value: 'x' } })

  const err = new Error('needs captcha')
  err.code = 'captcha_required'
  const bad = await bindResult(async () => {
    throw err
  })()
  assert.deepStrictEqual(bad, { ok: false, reason: 'needs captcha', code: 'captcha_required' })
})

test('auth.login keeps issued tokens out of the renderer response', async () => {
  const services = buildTestServices()
  const origFetch = global.fetch
  global.fetch = async () => ({
    ok: true,
    status: 200,
    text: async () => JSON.stringify({
      access_token: 'access-secret',
      refresh_token: 'refresh-secret',
      expires_in: 3600,
      refresh_token_expires_in: 7200,
    }),
  })
  try {
    const res = await services.auth.login('user@example.com', 'password123')
    assert.deepStrictEqual(res, { ok: true, value: { signedIn: true } })
    assert.doesNotMatch(JSON.stringify(res), /access-secret|refresh-secret/)
  } finally {
    global.fetch = origFetch
  }
})

test('auth.startQrLogin returns a local QR data URL and public device-code metadata', async () => {
  const services = buildTestServices()
  const origFetch = global.fetch
  global.fetch = async () => ({
    ok: true,
    status: 200,
    text: async () => JSON.stringify({
      device_code: 'device-secret',
      user_code: 'USER-CODE',
      expires_in: 300,
      interval: 2,
      verification_url: 'https://mypikpak.com/drive/qr-login',
      verification_uri_complete: 'https://mypikpak.com/drive/qr-login?user_code=USER-CODE',
    }),
  })
  try {
    const res = await services.auth.startQrLogin()
    assert.strictEqual(res.ok, true)
    assert.strictEqual(res.value.deviceCode, 'device-secret')
    assert.strictEqual(res.value.userCode, 'USER-CODE')
    assert.match(res.value.qrDataUrl, /^data:image\/png;base64,/)
  } finally {
    global.fetch = origFetch
  }
})


test('auth.logout clears tokens and persisted store', async () => {
  const tokenStore = new MemoryTokenStore()
  tokenStore.save({ access: 'a', refresh: 'r', accessExpiresAt: 1e12, refreshExpiresAt: 1e12 })
  const services = buildServices({
    tokenStore,
    settingsStore: { deviceId: () => 'wdi10.abcdef0123456789abcdef0123456789' },
    fileIndex: { searchByName: () => [], upsert() {} },
    transferManager: {
      listSnapshots: () => [], downloadUrl: () => '', uploadFile: () => '',
      pause: () => {}, resume: () => {}, cancel: () => {}, snapshot: () => ({}),
      setDownloadDirectory: () => {},
    },
    playerService: {
      available: () => true, start: () => ({}), stop: () => ({}), snapshot: () => ({}),
      setPaused: () => ({}), seek: () => ({}), setVolume: () => ({}), setSpeed: () => ({}),
      renderFrame: () => ({ width: 1, height: 1, format: 'rgb0', pixels: Buffer.alloc(4) }),
      probeSharedFrameBuffer: () => ({ supported: false }),
    },
  })
  // AuthManager loaded the seeded token at construction
  let status = await services.auth.status()
  assert.strictEqual(status.value.signedIn, true)

  const res = await services.auth.logout()
  assert.deepStrictEqual(res, { ok: true, value: { signedIn: false } })

  status = await services.auth.status()
  assert.strictEqual(status.value.signedIn, false)
  assert.strictEqual(status.value.hasRefreshToken, false)
  assert.strictEqual(status.value.canResume, false)
  assert.strictEqual(tokenStore.load(), null)
})

test('auth.status reports local token state without exposing token values', async () => {
  const tokenStore = new MemoryTokenStore()
  tokenStore.save({
    access: 'access-secret',
    refresh: 'refresh-secret',
    accessExpiresAt: Math.floor(Date.now() / 1000) + 3600,
    refreshExpiresAt: Math.floor(Date.now() / 1000) + 7200,
  })
  const services = buildServices({
    tokenStore,
    settingsStore: { deviceId: () => 'wdi10.abcdef0123456789abcdef0123456789' },
    fileIndex: { searchByName: () => [], upsert() {} },
    transferManager: {
      listSnapshots: () => [],
      downloadUrl: () => '',
      uploadFile: () => '',
      pause: () => {},
      resume: () => {},
      cancel: () => {},
      snapshot: () => ({}),
      setDownloadDirectory: () => {},
    },
    playerService: {
      available: () => true,
      start: () => ({ active: true }),
      stop: () => ({ active: false }),
      snapshot: () => ({ active: false }),
      setPaused: () => ({ paused: true }),
      seek: () => ({ position: 1 }),
      setVolume: () => ({ volume: 10 }),
      setSpeed: () => ({ speed: 1.5 }),
      renderFrame: () => ({ width: 1, height: 1, format: 'rgb0', pixels: Buffer.alloc(4) }),
      probeSharedFrameBuffer: () => ({ supported: false }),
    },
  })

  const status = await services.auth.status()
  assert.deepStrictEqual(status, {
    ok: true,
    value: { signedIn: true, hasRefreshToken: true, canResume: true },
  })
  assert.doesNotMatch(JSON.stringify(status), /access-secret|refresh-secret/)
})

test('auth.status reports resumable sessions from a valid refresh token without network', async () => {
  const tokenStore = new MemoryTokenStore()
  tokenStore.save({
    access: 'expired-access-secret',
    refresh: 'refresh-secret',
    accessExpiresAt: Math.floor(Date.now() / 1000) - 120,
    refreshExpiresAt: Math.floor(Date.now() / 1000) + 7200,
  })
  const services = buildServices({
    tokenStore,
    settingsStore: { deviceId: () => 'wdi10.abcdef0123456789abcdef0123456789' },
    fileIndex: { searchByName: () => [], upsert() {} },
  })
  const origFetch = global.fetch
  global.fetch = async () => {
    throw new Error('auth.status must not refresh over the network')
  }
  try {
    const status = await services.auth.status()
    assert.deepStrictEqual(status, {
      ok: true,
      value: { signedIn: false, hasRefreshToken: true, canResume: true },
    })
    assert.doesNotMatch(JSON.stringify(status), /expired-access-secret|refresh-secret/)
  } finally {
    global.fetch = origFetch
  }
})

test('auth.status does not mark expired refresh tokens as resumable', async () => {
  const tokenStore = new MemoryTokenStore()
  tokenStore.save({
    access: 'expired-access-secret',
    refresh: 'expired-refresh-secret',
    accessExpiresAt: Math.floor(Date.now() / 1000) - 120,
    refreshExpiresAt: Math.floor(Date.now() / 1000) - 1,
  })
  const services = buildServices({
    tokenStore,
    settingsStore: { deviceId: () => 'wdi10.abcdef0123456789abcdef0123456789' },
    fileIndex: { searchByName: () => [], upsert() {} },
  })

  const status = await services.auth.status()
  assert.deepStrictEqual(status, {
    ok: true,
    value: { signedIn: false, hasRefreshToken: true, canResume: false },
  })
})

test('client.search reads through the injected file index provider', async () => {
  const services = buildServices({
    tokenStore: new MemoryTokenStore(),
    settingsStore: { deviceId: () => 'wdi10.abcdef0123456789abcdef0123456789' },
    fileIndex: {
      searchByName(keywords, limit, offset) {
        assert.strictEqual(keywords, 'movie')
        assert.strictEqual(limit, 5)
        assert.strictEqual(offset, 10)
        return [{ id: 'folder-1', name: 'Movie Folder', kind: 'drive#folder' }]
      },
      upsert() {},
    },
  })

  const res = await services.client.search('movie', 5, 10)
  assert.deepStrictEqual(res, {
    ok: true,
    value: {
      files: [{ id: 'folder-1', name: 'Movie Folder', kind: 'drive#folder' }],
      nextPageToken: '',
    },
  })
})

test('client.listFiles indexes successful pages without leaking cache errors', async () => {
  const fileIndex = {
    indexed: [],
    searchByName: () => [],
    upsert(parentId, files, replaceParent) {
      this.indexed.push({ parentId, files, replaceParent })
      if (parentId === 'bad-cache') throw new Error('disk full')
    },
  }
  const tokenStore = new MemoryTokenStore()
  tokenStore.save({
    access: 'access-token',
    refresh: 'refresh-token',
    accessExpiresAt: 1e12,
    refreshExpiresAt: 1e12,
  })
  const services = buildServices({
    tokenStore,
    settingsStore: { deviceId: () => 'wdi10.abcdef0123456789abcdef0123456789' },
    fileIndex,
  })
  const origFetch = global.fetch
  global.fetch = async () => ({
    ok: true,
    status: 200,
    text: async () => JSON.stringify({
      files: [{ id: 'f1', name: 'A', kind: 'drive#file' }],
      next_page_token: 'p2',
    }),
  })
  try {
    const first = await services.client.listFiles('parent', '')
    assert.strictEqual(first.ok, true)
    assert.deepStrictEqual(fileIndex.indexed[0], {
      parentId: 'parent',
      files: first.value.files,
      replaceParent: true,
    })

    const second = await services.client.listFiles('parent', 'p2')
    assert.strictEqual(second.ok, true)
    assert.strictEqual(fileIndex.indexed[1].replaceParent, false)

    const cachedFailure = await services.client.listFiles('bad-cache', '')
    assert.strictEqual(cachedFailure.ok, true)
  } finally {
    global.fetch = origFetch
  }
})

test('transfer service routes expose snapshots and queue ids', async () => {
  const calls = []
  const transferManager = {
    listSnapshots: () => [{ id: 't1', state: 'queued' }],
    downloadUrl(fileId, name, url) {
      calls.push(['downloadUrl', fileId, name, url])
      return 'download-1'
    },
    uploadFile(filePathOrUrl, parentId) {
      calls.push(['uploadFile', filePathOrUrl, parentId])
      return 'upload-1'
    },
    pause: (id) => calls.push(['pause', id]),
    resume: (id) => calls.push(['resume', id]),
    cancel: (id) => calls.push(['cancel', id]),
    snapshot: (id) => ({ id, state: 'paused' }),
    setDownloadDirectory: (dirPath) => calls.push(['setDownloadDirectory', dirPath]),
  }
  const settingsStore = {
    deviceId: () => 'wdi10.abcdef0123456789abcdef0123456789',
    downloadPath: () => 'C:\\Downloads',
    setDownloadPath: (dirPath) => calls.push(['settings.setDownloadPath', dirPath]),
  }
  const services = buildServices({
    tokenStore: new MemoryTokenStore(),
    settingsStore,
    fileIndex: { searchByName: () => [], upsert() {} },
    transferManager,
  })

  assert.deepStrictEqual(await services.transfers.list(), {
    ok: true,
    value: [{ id: 't1', state: 'queued' }],
  })
  assert.deepStrictEqual(await services.transfers.downloadUrl('f1', 'movie.mkv', 'https://cdn/movie.mkv'), {
    ok: true,
    value: { id: 'download-1' },
  })
  assert.deepStrictEqual(await services.transfers.uploadFile('C:\\file.bin', ''), {
    ok: true,
    value: { id: 'upload-1' },
  })
  assert.deepStrictEqual(await services.transfers.pause('t1'), {
    ok: true,
    value: { id: 't1', state: 'paused' },
  })
  assert.deepStrictEqual(await services.transfers.setDownloadDirectory('D:\\PikPak'), {
    ok: true,
    value: { downloadPath: 'C:\\Downloads' },
  })
  assert.deepStrictEqual(calls, [
    ['downloadUrl', 'f1', 'movie.mkv', 'https://cdn/movie.mkv'],
    ['uploadFile', 'C:\\file.bin', ''],
    ['pause', 't1'],
    ['settings.setDownloadPath', 'D:\\PikPak'],
    ['setDownloadDirectory', 'D:\\PikPak'],
  ])
})

test('settings service routes persist preferences and clear local cache', async () => {
  const calls = []
  let prefs = { theme: 'dark', autoSync: true }
  let downloadPath = 'C:\\Downloads'
  const settingsStore = {
    deviceId: () => 'wdi10.abcdef0123456789abcdef0123456789',
    downloadPath: () => downloadPath,
    setDownloadPath: (dirPath) => { downloadPath = dirPath },
    preferences: () => ({ ...prefs }),
    setPreference: (key, value) => {
      prefs = { ...prefs, [key]: value }
      return { ...prefs }
    },
    setPreferences: (patch) => {
      prefs = { ...prefs, ...patch }
      return { ...prefs }
    },
  }
  const fileIndex = {
    searchByName: () => [],
    upsert() {},
    clear: () => calls.push(['clearCache']),
  }
  const transferManager = {
    listSnapshots: () => [],
    downloadUrl: () => '',
    uploadFile: () => '',
    pause() {},
    resume() {},
    cancel() {},
    snapshot: () => ({}),
    setDownloadDirectory: (dirPath) => calls.push(['setDownloadDirectory', dirPath]),
  }
  const services = buildServices({
    tokenStore: new MemoryTokenStore(),
    settingsStore,
    fileIndex,
    transferManager,
  })

  assert.deepStrictEqual(await services.settings.get(), {
    ok: true,
    value: {
      preferences: { theme: 'dark', autoSync: true },
      downloadPath: 'C:\\Downloads',
      cacheBytes: 0,
      version: '0.0.0',
    },
  })
  assert.deepStrictEqual(await services.settings.set('theme', 'light'), {
    ok: true,
    value: { preferences: { theme: 'light', autoSync: true } },
  })
  assert.deepStrictEqual(await services.settings.setMany({ autoSync: false }), {
    ok: true,
    value: { preferences: { theme: 'light', autoSync: false } },
  })
  assert.deepStrictEqual(await services.settings.clearCache(), {
    ok: true,
    value: { cacheBytes: 0 },
  })
  assert.deepStrictEqual(calls, [['clearCache']])
})

test('settings service opens only mapped official pages', async () => {
  const opened = []
  const services = buildServices({
    tokenStore: new MemoryTokenStore(),
    settingsStore: { deviceId: () => 'wdi10.abcdef0123456789abcdef0123456789' },
    fileIndex: { searchByName: () => [], upsert() {} },
    transferManager: {
      listSnapshots: () => [],
      downloadUrl: () => '',
      uploadFile: () => '',
      pause() {},
      resume() {},
      cancel() {},
      snapshot: () => ({}),
      setDownloadDirectory() {},
    },
    openExternal: (url) => opened.push(url),
  })

  for (const [page, url] of Object.entries(OFFICIAL_PAGES)) {
    assert.deepStrictEqual(await services.settings.openOfficialPage(page), {
      ok: true,
      value: { page, url },
    })
  }
  assert.deepStrictEqual(opened, Object.values(OFFICIAL_PAGES))
  assert.deepStrictEqual(await services.settings.openOfficialPage('https://example.test'), {
    ok: false,
    reason: 'unknown official page',
  })
})

test('service registry wires transfer change notifications when requested', () => {
  class FakeTransferManager extends EventEmitter {
    listSnapshots() { return [{ id: 't1', state: 'running' }] }
    downloadUrl() { return '' }
    uploadFile() { return '' }
    pause() {}
    resume() {}
    cancel() {}
    snapshot() { return {} }
    setDownloadDirectory() {}
  }
  const notifications = []
  const transferManager = new FakeTransferManager()
  buildServices({
    tokenStore: new MemoryTokenStore(),
    settingsStore: { deviceId: () => 'wdi10.abcdef0123456789abcdef0123456789' },
    fileIndex: { searchByName: () => [], upsert() {} },
    transferManager,
    onTransfersChanged: (snapshots) => notifications.push(snapshots),
  })

  transferManager.emit('entryChanged')

  assert.deepStrictEqual(notifications, [[{ id: 't1', state: 'running' }]])
})

test('service registry wires player event notifications when requested', () => {
  class FakePlayerService extends EventEmitter {
    available() { return true }
    start() { return { active: true } }
    stop() { return { active: false } }
    snapshot() { return { active: false } }
    setPaused() { return { paused: true } }
    seek() { return { position: 1 } }
    setVolume() { return { volume: 10 } }
    setSpeed() { return { speed: 1.5 } }
    renderFrame() { return { width: 1, height: 1, format: 'rgb0', pixels: Buffer.alloc(4) } }
    probeSharedFrameBuffer(buffer) { return { supported: buffer instanceof SharedArrayBuffer } }
  }
  const notifications = []
  const playerService = new FakePlayerService()
  buildServices({
    tokenStore: new MemoryTokenStore(),
    settingsStore: { deviceId: () => 'wdi10.abcdef0123456789abcdef0123456789' },
    fileIndex: { searchByName: () => [], upsert() {} },
    playerService,
    onPlayerEvent: (event) => notifications.push(event),
  })

  playerService.emit('event', { type: 'frame-ready' })

  assert.deepStrictEqual(notifications, [{ type: 'frame-ready' }])
})
