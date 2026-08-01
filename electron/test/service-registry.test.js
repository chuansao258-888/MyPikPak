const test = require('node:test')
const assert = require('node:assert')
const { EventEmitter } = require('node:events')
const fs = require('node:fs')
const os = require('node:os')
const path = require('node:path')
const {
  buildServices,
  bindResult,
  disposeServiceRegistry,
  OFFICIAL_PAGES,
  SERVICE_REGISTRY_QUEUE_UPLOAD_SELECTION,
} = require('../services')
const { MemoryTokenStore } = require('../services/persistence/memory-token-store')

function buildTestServices(options = {}) {
  const fileIndex = {
    indexed: [],
    upsert(parentId, files, replaceParent) {
      this.indexed.push({ parentId, files, replaceParent })
    },
  }
  return buildServices({
    tokenStore: new MemoryTokenStore(),
    settingsStore: { deviceId: () => 'wdi10.abcdef0123456789abcdef0123456789' },
    fileIndex,
    globalFileIndexer: {
      status: () => ({ status: 'ready', hasCompleteIndex: true }),
      rebuild: () => ({ status: 'ready', hasCompleteIndex: true }),
      cancel: () => ({ cancelled: false }),
      query: () => ({ files: [], nextOffset: null }),
      recent: () => ({ files: [], nextOffset: null }),
      starred: () => ({ files: [], nextOffset: null }),
      patchStarred: () => true,
      markStale: () => false,
      sessionChanged: () => {},
      initialize: () => {},
      clearCurrentAccount: () => ({ cleared: false }),
    },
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
    ...options,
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
  assert.strictEqual(typeof services.auth.cancelQrLogin, 'function')

  const clientMethods = [
    'listFiles',
    'listTrash',
    'createFolder',
    'renameFile',
    'moveFile',
    'copyFile',
    'starFile',
    'trashFile',
    'restoreFiles',
    'deleteFiles',
    'batchMove',
    'batchCopy',
    'batchStar',
    'batchTrash',
    'batchUntrash',
    'batchDelete',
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
  for (const method of ['createLinks', 'listTasks', 'listActiveTasks', 'deleteTask', 'clearTasks']) {
    assert.strictEqual(typeof services.cloud[method], 'function', method)
  }
  for (const method of ['list', 'pickDownloadDirectory', 'downloadUrl', 'pause', 'resume', 'cancel', 'remove', 'clearFinished', 'setDownloadDirectory']) {
    assert.strictEqual(typeof services.transfers[method], 'function', method)
  }
  assert.strictEqual(services.transfers.pickUploadFile, undefined)
  assert.strictEqual(services.transfers.uploadFile, undefined)
  assert.strictEqual(typeof services[SERVICE_REGISTRY_QUEUE_UPLOAD_SELECTION], 'function')
  for (const method of ['available', 'start', 'stop', 'snapshot', 'setPaused', 'seek', 'setVolume', 'setSpeed', 'loadCloudSubtitle', 'renderFrame', 'probeSharedFrameBuffer']) {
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

  const secretError = new Error('failed https://api.example/file?access_token=secret refresh_token=secret-value')
  secretError.code = 'safe_code'
  const sanitized = await bindResult(async () => { throw secretError })()
  assert.strictEqual(sanitized.code, 'safe_code')
  assert.doesNotMatch(sanitized.reason, /api\.example|secret-value|access_token=secret/)
})

test('auth.login keeps issued tokens out of the renderer response', async () => {
  const services = buildTestServices()
  const origFetch = global.fetch
  global.fetch = async (url, options) => {
    assert.strictEqual(new URL(url).pathname, '/v1/auth/signin')
    assert.deepStrictEqual(JSON.parse(options.body), {
      client_id: 'YvtoWO6GNHiuCl7x',
      username: 'user@example.com',
      password: 'password123',
    })
    assert.doesNotMatch(options.body, /client_secret|grant_type/)
    return {
      ok: true,
      status: 200,
      text: async () => JSON.stringify({
        access_token: 'access-secret',
        refresh_token: 'refresh-secret',
        expires_in: 3600,
        refresh_token_expires_in: 7200,
      }),
    }
  }
  for (const method of ['status', 'rebuild', 'cancel', 'query']) {
    assert.strictEqual(typeof services.search[method], 'function', method)
  }
  for (const method of ['recent', 'starred']) {
    assert.strictEqual(typeof services.search[method], 'function', method)
  }
  for (const method of ['list', 'clear']) {
    assert.strictEqual(typeof services.history[method], 'function', method)
  }
  try {
    const res = await services.auth.login('user@example.com', 'password123')
    assert.deepStrictEqual(res, { ok: true, value: { signedIn: true } })
    assert.doesNotMatch(JSON.stringify(res), /access-secret|refresh-secret/)
  } finally {
    global.fetch = origFetch
  }
})

test('QR login keeps device_code in Main and exposes only an opaque attempt id', async () => {
  const services = buildTestServices()
  const origFetch = global.fetch
  let calls = 0
  global.fetch = async (_url, options) => {
    calls += 1
    if (calls === 1) {
      return {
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
      }
    }
    assert.strictEqual(JSON.parse(options.body).device_code, 'device-secret')
    return {
      ok: false,
      status: 400,
      text: async () => JSON.stringify({ error: 'authorization_pending' }),
    }
  }
  try {
    const res = await services.auth.startQrLogin()
    assert.strictEqual(res.ok, true)
    assert.match(res.value.attemptId, /^[0-9a-f]{32}$/)
    assert.strictEqual(res.value.userCode, 'USER-CODE')
    assert.match(res.value.qrDataUrl, /^data:image\/png;base64,/)
    assert.doesNotMatch(JSON.stringify(res), /device-secret|deviceCode|verificationUri/)
    assert.deepStrictEqual(await services.auth.pollQrLogin(res.value.attemptId), {
      ok: true,
      value: { signedIn: false, pending: true, reason: 'authorization_pending', interval: 2 },
    })
  } finally {
    global.fetch = origFetch
  }
})

test('batch client routes normalize partial results without accepting foreign ids', async () => {
  let stale = 0
  const services = buildTestServices({
    client: {
      batchTrash: async () => ({ requested: 3, succeeded: 2, failedIds: ['b', 'foreign'] }),
    },
    globalFileIndexer: {
      status: () => ({}), rebuild: () => ({}), cancel: () => ({}), query: () => ({}),
      recent: () => ({}), starred: () => ({}), markStale: () => { stale += 1 },
      sessionChanged: () => {}, clearCurrentAccount: () => ({}),
    },
  })
  const result = await services.client.batchTrash(['a', 'b', 'c'])
  assert.deepStrictEqual(result, { ok: true, value: { requested: 3, succeeded: 2, failedIds: ['b'] } })
  assert.strictEqual(stale, 1)
})

test('transfers.list waits for the manager restore barrier', async () => {
  let release
  const barrier = new Promise((resolve) => { release = resolve })
  const transferManager = {
    ready: () => barrier,
    snapshotEnvelope: () => ({ kind: 'snapshot', revision: 1, entries: [{ id: 'restored' }] }),
    listSnapshots: () => [],
    downloadUrl: () => '',
    uploadFile: () => '',
    pause: () => {}, resume: () => {}, cancel: () => {}, snapshot: () => ({}),
    setDownloadDirectory: () => {},
  }
  const services = buildTestServices({ transferManager })
  const pending = services.transfers.list()
  let settled = false
  pending.finally(() => { settled = true })
  await new Promise((resolve) => setImmediate(resolve))
  assert.equal(settled, false)
  release()
  assert.deepEqual(await pending, { ok: true, value: {
    kind: 'snapshot', revision: 1, entries: [{ id: 'restored' }],
  } })
})

test('service registry keeps player disposal outside the Renderer route surface', async () => {
  let disposed = 0
  const services = buildServices({
    playerService: {
      on() {},
      dispose() { disposed += 1 },
    },
    transferManager: {
      on() {},
      listSnapshots: () => [],
      setDownloadDirectory() {},
    },
    settingsStore: {
      deviceId: () => 'device-id',
      downloadPath: () => '',
    },
  })
  assert.strictEqual(services.dispose, undefined)
  await disposeServiceRegistry(services)
  assert.strictEqual(disposed, 1)
})

test('QR Main owner prefers short URI, resets interval, and cancels the only attempt', async () => {
  let encodedText = ''
  const services = buildTestServices({
    qrEncode: async (text) => {
      encodedText = text
      return 'data:image/png;base64,qr'
    },
  })
  const origFetch = global.fetch
  let tokenPolls = 0
  global.fetch = async (url) => {
    const path = new URL(url).pathname
    if (path === '/v1/auth/device/code') {
      return {
        ok: true,
        status: 200,
        text: async () => JSON.stringify({
          device_code: 'device-secret',
          user_code: 'USER-CODE',
          expires_in: 300,
          interval: 2,
          verification_url: 'https://mypikpak.com/drive/qr-login',
          verification_uri_complete: 'https://mypikpak.com/drive/qr-login?user_code=USER-CODE',
          short_uri_complete: 'https://mypikpak.com/s/short-code',
        }),
      }
    }
    tokenPolls += 1
    return {
      ok: false,
      status: 400,
      text: async () => JSON.stringify({ error: tokenPolls === 1 ? 'slow_down' : 'authorization_pending' }),
    }
  }
  try {
    const started = await services.auth.startQrLogin()
    assert.strictEqual(started.ok, true)
    assert.strictEqual(encodedText, 'https://mypikpak.com/s/short-code')
    assert.deepStrictEqual(await services.auth.pollQrLogin(started.value.attemptId), {
      ok: true,
      value: { signedIn: false, pending: true, slowDown: true, reason: 'slow_down', interval: 4 },
    })
    assert.deepStrictEqual(await services.auth.pollQrLogin(started.value.attemptId), {
      ok: true,
      value: { signedIn: false, pending: true, reason: 'authorization_pending', interval: 2 },
    })
    assert.deepStrictEqual(await services.auth.cancelQrLogin(started.value.attemptId), {
      ok: true,
      value: { cancelled: true },
    })
    const afterCancel = await services.auth.pollQrLogin(started.value.attemptId)
    assert.strictEqual(afterCancel.ok, false)
    assert.strictEqual(afterCancel.code, 'qr_attempt_expired')
    assert.doesNotMatch(JSON.stringify(started), /device-secret|deviceCode/)
  } finally {
    global.fetch = origFetch
  }
})

test('starting a new QR login invalidates the previous Main-owned attempt', async () => {
  const services = buildTestServices({ qrEncode: async () => 'data:image/png;base64,qr' })
  const origFetch = global.fetch
  let starts = 0
  global.fetch = async (url) => {
    if (new URL(url).pathname !== '/v1/auth/device/code') throw new Error('old attempt must not poll')
    starts += 1
    return {
      ok: true,
      status: 200,
      text: async () => JSON.stringify({
        device_code: `device-secret-${starts}`,
        user_code: `CODE-${starts}`,
        expires_in: 300,
        interval: 2,
        verification_uri_complete: `https://mypikpak.com/drive/qr-login?user_code=CODE-${starts}`,
      }),
    }
  }
  try {
    const first = await services.auth.startQrLogin()
    const second = await services.auth.startQrLogin()
    assert.notStrictEqual(first.value.attemptId, second.value.attemptId)
    const stale = await services.auth.pollQrLogin(first.value.attemptId)
    assert.strictEqual(stale.ok, false)
    assert.strictEqual(stale.code, 'qr_attempt_expired')
  } finally {
    global.fetch = origFetch
  }
})

test('successful QR session replacement returns success and consumes its Main attempt', async () => {
  const services = buildTestServices({ qrEncode: async () => 'data:image/png;base64,qr' })
  const origFetch = global.fetch
  global.fetch = async (url) => {
    const path = new URL(url).pathname
    if (path === '/v1/auth/device/code') {
      return {
        ok: true,
        status: 200,
        text: async () => JSON.stringify({
          device_code: 'device-secret',
          user_code: 'USER-CODE',
          expires_in: 300,
          interval: 2,
          verification_uri_complete: 'https://mypikpak.com/drive/qr-login?user_code=USER-CODE',
        }),
      }
    }
    return {
      ok: true,
      status: 200,
      text: async () => JSON.stringify({
        access_token: 'qr-access',
        refresh_token: 'qr-refresh',
        expires_in: 3600,
        refresh_token_expires_in: 7200,
      }),
    }
  }
  try {
    const started = await services.auth.startQrLogin()
    assert.deepStrictEqual(await services.auth.pollQrLogin(started.value.attemptId), {
      ok: true,
      value: { signedIn: true, pending: false },
    })
    const consumed = await services.auth.pollQrLogin(started.value.attemptId)
    assert.strictEqual(consumed.ok, false)
    assert.strictEqual(consumed.code, 'qr_attempt_expired')
  } finally {
    global.fetch = origFetch
  }
})

test('a different successful login invalidates the previous QR attempt immediately', async () => {
  const services = buildTestServices({ qrEncode: async () => 'data:image/png;base64,qr' })
  const origFetch = global.fetch
  let tokenPolls = 0
  global.fetch = async (url) => {
    const path = new URL(url).pathname
    if (path === '/v1/auth/device/code') {
      return {
        ok: true,
        status: 200,
        text: async () => JSON.stringify({
          device_code: 'device-secret',
          user_code: 'USER-CODE',
          expires_in: 300,
          interval: 2,
          verification_uri_complete: 'https://mypikpak.com/drive/qr-login?user_code=USER-CODE',
        }),
      }
    }
    if (path === '/v1/auth/signin') {
      return {
        ok: true,
        status: 200,
        text: async () => JSON.stringify({
          access_token: 'password-access',
          refresh_token: 'password-refresh',
          expires_in: 3600,
          refresh_token_expires_in: 7200,
        }),
      }
    }
    tokenPolls += 1
    throw new Error('stale QR attempt must not poll')
  }
  try {
    const started = await services.auth.startQrLogin()
    assert.strictEqual((await services.auth.login('plain-user', 'password')).ok, true)
    const stale = await services.auth.pollQrLogin(started.value.attemptId)
    assert.strictEqual(stale.ok, false)
    assert.strictEqual(stale.code, 'qr_attempt_expired')
    assert.strictEqual(tokenPolls, 0)
  } finally {
    global.fetch = origFetch
  }
})

test('cancelling an in-flight QR poll prevents its late success from writing tokens', async () => {
  const services = buildTestServices({ qrEncode: async () => 'data:image/png;base64,qr' })
  const origFetch = global.fetch
  let markPollStarted
  let releasePoll
  const pollStarted = new Promise(resolve => { markPollStarted = resolve })
  const pollGate = new Promise(resolve => { releasePoll = resolve })
  global.fetch = async (url) => {
    const path = new URL(url).pathname
    if (path === '/v1/auth/device/code') {
      return {
        ok: true,
        status: 200,
        text: async () => JSON.stringify({
          device_code: 'device-secret',
          user_code: 'USER-CODE',
          expires_in: 300,
          interval: 2,
          verification_uri_complete: 'https://mypikpak.com/drive/qr-login?user_code=USER-CODE',
        }),
      }
    }
    markPollStarted()
    await pollGate
    return {
      ok: true,
      status: 200,
      text: async () => JSON.stringify({
        access_token: 'late-qr-access',
        refresh_token: 'late-qr-refresh',
        expires_in: 3600,
        refresh_token_expires_in: 7200,
      }),
    }
  }
  try {
    const started = await services.auth.startQrLogin()
    const polling = services.auth.pollQrLogin(started.value.attemptId)
    await pollStarted
    assert.strictEqual((await services.auth.cancelQrLogin(started.value.attemptId)).value.cancelled, true)
    releasePoll()
    const result = await polling
    assert.strictEqual(result.ok, false)
    assert.strictEqual(result.code, 'qr_attempt_changed')
    assert.deepStrictEqual((await services.auth.status()).value, {
      signedIn: false,
      hasRefreshToken: false,
      canResume: false,
    })
    assert.doesNotMatch(JSON.stringify(result), /late-qr-access|late-qr-refresh/)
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
    fileIndex: { upsert() {} },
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

test('auth.logout invalidates captcha work and clears the isolated OAuth session', async () => {
  let captchaResets = 0
  let oauthClears = 0
  const tokenStore = new MemoryTokenStore()
  tokenStore.save({ access: 'a', refresh: 'r', accessExpiresAt: 1e12, refreshExpiresAt: 1e12 })
  const services = buildServices({
    tokenStore,
    settingsStore: { deviceId: () => 'wdi10.abcdef0123456789abcdef0123456789' },
    fileIndex: { upsert() {} },
    captchaCoordinator: { reset: () => { captchaResets += 1 } },
    clearOAuthSession: async () => { oauthClears += 1 },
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

  const result = await services.auth.logout()
  assert.deepStrictEqual(result, { ok: true, value: { signedIn: false } })
  assert.strictEqual(captchaResets, 1)
  assert.strictEqual(oauthClears, 1)
})

test('logout during QR start prevents a late device code from becoming an IPC attempt', async () => {
  const services = buildTestServices()
  const origFetch = global.fetch
  let release
  const gate = new Promise(resolve => { release = resolve })
  global.fetch = async () => {
    await gate
    return {
      ok: true,
      status: 200,
      text: async () => JSON.stringify({
        device_code: 'late-device-secret',
        user_code: 'LATE-CODE',
        expires_in: 300,
        interval: 2,
        verification_url: 'https://mypikpak.com/drive/qr-login',
      }),
    }
  }
  try {
    const starting = services.auth.startQrLogin()
    await services.auth.logout()
    release()
    const result = await starting
    assert.strictEqual(result.ok, false)
    assert.strictEqual(result.code, 'auth_session_changed')
    assert.doesNotMatch(JSON.stringify(result), /late-device-secret/)
  } finally {
    global.fetch = origFetch
  }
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
    fileIndex: { upsert() {} },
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
    fileIndex: { upsert() {} },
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
    fileIndex: { upsert() {} },
  })

  const status = await services.auth.status()
  assert.deepStrictEqual(status, {
    ok: true,
    value: { signedIn: false, hasRefreshToken: true, canResume: false },
  })
})

test('search.query reads through the dedicated global index owner', async () => {
  const calls = []
  const services = buildServices({
    tokenStore: new MemoryTokenStore(),
    settingsStore: { deviceId: () => 'wdi10.abcdef0123456789abcdef0123456789' },
    fileIndex: { upsert() {} },
    globalFileIndexer: {
      query(keywords, limit, offset) {
        assert.strictEqual(keywords, 'movie')
        assert.strictEqual(limit, 5)
        assert.strictEqual(offset, 10)
        calls.push('query')
        return {
          files: [{ id: 'folder-1', name: 'Movie Folder', kind: 'drive#folder' }],
          nextOffset: null,
          status: { status: 'ready', hasCompleteIndex: true },
        }
      },
      status: () => ({ status: 'ready', hasCompleteIndex: true }),
      rebuild: () => ({ status: 'ready', hasCompleteIndex: true }),
      cancel: () => ({ cancelled: false }),
      sessionChanged: () => {},
      clearCurrentAccount: () => ({}),
    },
  })

  const res = await services.search.query('movie', 5, 10)
  assert.deepStrictEqual(res, {
    ok: true,
    value: {
      files: [{ id: 'folder-1', name: 'Movie Folder', kind: 'drive#folder' }],
      nextOffset: null,
      status: { status: 'ready', hasCompleteIndex: true },
    },
  })
  assert.deepStrictEqual(calls, ['query'])
})

test('successful cloud mutations mark the complete search generation stale', async () => {
  const tokenStore = new MemoryTokenStore()
  tokenStore.save({
    access: 'access-token',
    refresh: 'refresh-token',
    accessExpiresAt: 1e12,
    refreshExpiresAt: 1e12,
  })
  let staleCalls = 0
  const globalFileIndexer = {
    status: () => ({ status: 'ready', hasCompleteIndex: true }),
    rebuild: () => ({}),
    cancel: () => ({}),
    query: () => ({ files: [] }),
    markStale: () => { staleCalls += 1; return true },
    sessionChanged: () => {},
    clearCurrentAccount: () => ({}),
  }
  let status = 200
  const services = buildTestServices({
    tokenStore,
    globalFileIndexer,
    fetch: async () => ({
      ok: status >= 200 && status < 300,
      status,
      text: async () => JSON.stringify(status === 200 ? { file: { id: 'folder-1' } } : { error: 'bad request' }),
      headers: { get: () => null },
    }),
  })

  assert.strictEqual((await services.client.createFolder('New', '')).ok, true)
  assert.strictEqual(staleCalls, 1)
  status = 400
  assert.strictEqual((await services.client.createFolder('Bad', '')).ok, false)
  assert.strictEqual(staleCalls, 1)
})

test('successful star mutations patch the active index without staling it', async () => {
  const tokenStore = new MemoryTokenStore()
  tokenStore.save({ access: 'access-token', refresh: 'refresh-token', accessExpiresAt: 1e12, refreshExpiresAt: 1e12 })
  const patches = []
  let staleCalls = 0
  const services = buildTestServices({
    tokenStore,
    globalFileIndexer: {
      status: () => ({}), rebuild: () => ({}), cancel: () => ({}), query: () => ({}),
      recent: () => ({}), starred: () => ({}),
      patchStarred: (fileId, starred) => { patches.push({ fileId, starred }); return true },
      markStale: () => { staleCalls += 1; return true },
      sessionChanged: () => {}, clearCurrentAccount: () => ({}),
    },
    fetch: async () => ({ ok: true, status: 200, text: async () => '{}', headers: { get: () => null } }),
  })
  const result = await services.client.starFile('file-1', true)
  assert.strictEqual(result.ok, true)
  assert.deepStrictEqual(patches, [{ fileId: 'file-1', starred: true }])
  assert.strictEqual(staleCalls, 0)
})

test('failed provider star mutation leaves the local index untouched', async () => {
  const tokenStore = new MemoryTokenStore()
  tokenStore.save({ access: 'access-token', refresh: 'refresh-token', accessExpiresAt: 1e12, refreshExpiresAt: 1e12 })
  let patchCalls = 0
  let staleCalls = 0
  const services = buildTestServices({
    tokenStore,
    globalFileIndexer: {
      status: () => ({}), rebuild: () => ({}), cancel: () => ({}), query: () => ({}),
      recent: () => ({}), starred: () => ({}),
      patchStarred: () => { patchCalls += 1; return true },
      markStale: () => { staleCalls += 1; return true },
      sessionChanged: () => {}, clearCurrentAccount: () => ({}),
    },
    fetch: async () => ({
      ok: false, status: 400, text: async () => JSON.stringify({ error: 'bad request' }), headers: { get: () => null },
    }),
  })
  const result = await services.client.starFile('file-1', true)
  assert.strictEqual(result.ok, false)
  assert.strictEqual(patchCalls, 0)
  assert.strictEqual(staleCalls, 0)
})

test('history routes expose only Main-owned list and clear operations', async () => {
  const calls = []
  const services = buildTestServices({
    playbackHistoryObserver: {
      list: async () => { calls.push('list'); return [{ fileId: 'v1' }] },
      clear: async () => { calls.push('clear'); return { cleared: true } },
    },
  })
  assert.deepStrictEqual(await services.history.list(), { ok: true, value: [{ fileId: 'v1' }] })
  assert.deepStrictEqual(await services.history.clear(), { ok: true, value: { cleared: true } })
  assert.deepStrictEqual(calls, ['list', 'clear'])
  assert.strictEqual(services.history.record, undefined)
})

test('logout asks the index owner to delete the current account scope', async () => {
  let clearCalls = 0
  const services = buildTestServices({
    globalFileIndexer: {
      status: () => ({}), rebuild: () => ({}), cancel: () => ({}), query: () => ({}),
      markStale: () => false, sessionChanged: () => {},
      clearCurrentAccount: () => { clearCalls += 1; return { cleared: true } },
    },
  })
  const result = await services.auth.logout()
  assert.strictEqual(result.ok, true)
  assert.strictEqual(clearCalls, 1)
})

test('client.listFiles indexes successful pages without leaking cache errors', async () => {
  const fileIndex = {
    indexed: [],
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

test('transfer service routes expose snapshots and download queue ids without local upload paths', async () => {
  const calls = []
  const transferManager = {
    listSnapshots: () => [{ id: 't1', state: 'queued' }],
    snapshotEnvelope: () => ({ kind: 'snapshot', revision: 7, entries: [{ id: 't1', state: 'queued' }] }),
    downloadUrl(fileId, name, url) {
      calls.push(['downloadUrl', fileId, name, url])
      return 'download-1'
    },
    pause: (id) => calls.push(['pause', id]),
    resume: (id) => calls.push(['resume', id]),
    cancel: (id) => calls.push(['cancel', id]),
    clearFinished: () => { calls.push(['clearFinished']); return { cleared: 2 } },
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
    fileIndex: { upsert() {} },
    transferManager,
  })

  assert.deepStrictEqual(await services.transfers.list(), {
    ok: true,
    value: { kind: 'snapshot', revision: 7, entries: [{ id: 't1', state: 'queued' }] },
  })
  assert.deepStrictEqual(await services.transfers.downloadUrl('f1', 'movie.mkv', 'https://cdn/movie.mkv'), {
    ok: true,
    value: { id: 'download-1' },
  })
  assert.deepStrictEqual(await services.transfers.pause('t1'), {
    ok: true,
    value: { id: 't1', state: 'paused' },
  })
  assert.deepStrictEqual(await services.transfers.clearFinished(), {
    ok: true,
    value: { cleared: 2 },
  })
  assert.deepStrictEqual(await services.transfers.setDownloadDirectory('D:\\PikPak'), {
    ok: true,
    value: { downloadPath: 'C:\\Downloads' },
  })
  assert.deepStrictEqual(calls, [
    ['downloadUrl', 'f1', 'movie.mkv', 'https://cdn/movie.mkv'],
    ['pause', 't1'],
    ['clearFinished'],
    ['settings.setDownloadPath', 'D:\\PikPak'],
    ['setDownloadDirectory', 'D:\\PikPak'],
  ])
})

test('Main-only upload selection owner delegates without adding local paths to the public registry', async () => {
  const calls = []
  const owner = {
    queue(kind, parentId, context) {
      calls.push([kind, parentId, context])
      return { ok: true, value: { kind, canceled: true } }
    },
  }
  const services = buildTestServices({ uploadSelectionCoordinator: owner })
  const sender = { isDestroyed: () => false }
  const context = { sender, parentWindow: null }

  assert.deepStrictEqual(
    await services[SERVICE_REGISTRY_QUEUE_UPLOAD_SELECTION]('files', 'parent', context),
    { ok: true, value: { kind: 'files', canceled: true } }
  )
  assert.deepStrictEqual(calls, [['files', 'parent', context]])
  assert.strictEqual(services.transfers.pickUploadFile, undefined)
  assert.strictEqual(services.transfers.uploadFile, undefined)
})

test('upload completion invalidates the index and session changes cancel prior-epoch uploads', async () => {
  class FakeTransferManager extends EventEmitter {
    listSnapshots() { return [] }
    downloadUrl() { return '' }
    pause() {}
    resume() {}
    cancel() {}
    clearFinished() { return { cleared: 0 } }
    snapshot() { return {} }
    setDownloadDirectory() {}
    cancelUploadsOutsideEpoch(epoch) { this.canceledEpochs.push(epoch) }
  }
  const transferManager = new FakeTransferManager()
  transferManager.canceledEpochs = []
  let stale = 0
  const services = buildTestServices({
    transferManager,
    globalFileIndexer: {
      status: () => ({ status: 'ready', hasCompleteIndex: true }),
      rebuild: () => ({}), cancel: () => ({}), query: () => ({}), recent: () => ({}), starred: () => ({}),
      patchStarred: () => true, markStale: () => { stale += 1 }, sessionChanged: () => {}, initialize: () => {},
      clearCurrentAccount: () => ({}),
    },
  })

  transferManager.emit('transferFinished', { id: 'upload-1', direction: 'up' })
  transferManager.emit('transferFinished', { id: 'download-1', direction: 'down' })
  await services.auth.logout()

  assert.strictEqual(stale, 1)
  assert.deepStrictEqual(transferManager.canceledEpochs, [1])
  await disposeServiceRegistry(services)
  transferManager.emit('transferFinished', { id: 'late', direction: 'up' })
  assert.strictEqual(stale, 1)
})

test('cloud active-task route delegates without exposing caller-controlled filters', async () => {
  const calls = []
  const offlineTaskService = {
    createLinks() { return {} },
    listTasks() { return { tasks: [] } },
    listActiveTasks(...args) {
      calls.push(args)
      return { tasks: [{ id: 'active-1', phase: 'PHASE_TYPE_RUNNING' }] }
    },
    deleteTask() { return { deleted: 1 } },
    clearTasks() { return { deleted: 0, chunks: 0 } },
  }
  const services = buildServices({
    tokenStore: new MemoryTokenStore(),
    settingsStore: { deviceId: () => 'wdi10.abcdef0123456789abcdef0123456789' },
    fileIndex: { upsert() {} },
    offlineTaskService,
  })

  assert.deepStrictEqual(await services.cloud.listActiveTasks(), {
    ok: true,
    value: { tasks: [{ id: 'active-1', phase: 'PHASE_TYPE_RUNNING' }] },
  })
  assert.deepStrictEqual(calls, [[]])
})

test('cloud task deletion forwards only the explicit cloud-file checkbox', async () => {
  const calls = []
  const offlineTaskService = {
    createLinks() { return {} },
    listTasks() { return { tasks: [] } },
    listActiveTasks() { return { tasks: [] } },
    deleteTask(...args) {
      calls.push(args)
      return { deleted: 1 }
    },
    clearTasks() { return { deleted: 0, chunks: 0 } },
  }
  const services = buildServices({
    tokenStore: new MemoryTokenStore(),
    settingsStore: { deviceId: () => 'wdi10.abcdef0123456789abcdef0123456789' },
    fileIndex: { upsert() {} },
    offlineTaskService,
  })

  assert.deepStrictEqual(await services.cloud.deleteTask('task-1'), { ok: true, value: { deleted: 1 } })
  assert.deepStrictEqual(await services.cloud.deleteTask('task-2', {
    deleteCloudFile: true,
    ignoredPath: 'C:\\secret\\file.bin',
  }), { ok: true, value: { deleted: 1 } })
  assert.deepStrictEqual(await services.cloud.deleteTask('task-3', { deleteCloudFile: 'true' }), { ok: true, value: { deleted: 1 } })
  assert.deepStrictEqual(await services.cloud.deleteTask('task-4', { deleteCloudFile: 1 }), { ok: true, value: { deleted: 1 } })
  assert.deepStrictEqual(calls, [
    ['task-1', { deleteFiles: false }],
    ['task-2', { deleteFiles: true }],
    ['task-3', { deleteFiles: false }],
    ['task-4', { deleteFiles: false }],
  ])
})

test('transfer record removal keeps local paths inside the manager boundary', async () => {
  const calls = []
  const services = buildTestServices({
    transferManager: {
      listSnapshots: () => [],
      downloadUrl: () => '',
      uploadFile: () => '',
      pause: () => {},
      resume: () => {},
      cancel: () => {},
      clearFinished: () => ({ cleared: 0 }),
      snapshot: () => ({}),
      setDownloadDirectory: () => {},
      removeEntry(...args) {
        calls.push(args)
        return { removed: true, localFileDeleted: true, localFileError: '' }
      },
    },
  })

  const result = await services.transfers.remove('transfer-1', {
    deleteLocalFile: true,
    destPath: 'C:\\secret\\file.bin',
  })

  assert.deepStrictEqual(result, {
    ok: true,
    value: { removed: true, localFileDeleted: true, localFileError: '' },
  })
  assert.deepStrictEqual(calls, [['transfer-1', { deleteLocalFile: true }]])
  assert.equal(JSON.stringify(result).includes('C:\\secret'), false)
})

test('transfer removal treats truthy non-booleans as a record-only delete and preserves safe timeout reasons', async () => {
  const calls = []
  const services = buildTestServices({
    transferManager: {
      listSnapshots: () => [],
      downloadUrl: () => '',
      uploadFile: () => '',
      pause: () => {},
      resume: () => {},
      cancel: () => {},
      clearFinished: () => ({ cleared: 0 }),
      snapshot: () => ({}),
      setDownloadDirectory: () => {},
      removeEntry(...args) {
        calls.push(args)
        return args[0] === 'slow'
          ? { removed: false, reason: 'transfer did not stop in time' }
          : { removed: true, localFileDeleted: false, localFileError: '' }
      },
    },
  })

  assert.deepStrictEqual(await services.transfers.remove('record-only', { deleteLocalFile: 'false' }), {
    ok: true,
    value: { removed: true, localFileDeleted: false, localFileError: '' },
  })
  assert.deepStrictEqual(await services.transfers.remove('slow', { deleteLocalFile: true }), {
    ok: false,
    reason: 'transfer did not stop in time',
  })
  assert.deepStrictEqual(calls, [
    ['record-only', { deleteLocalFile: false }],
    ['slow', { deleteLocalFile: true }],
  ])
})

test('default transfer manager uses only the explicitly injected data transport', async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'pikpak-service-transfer-'))
  const transportCalls = []
  const previousFetch = global.fetch
  global.fetch = async () => { throw new Error('global fetch must not be used by transfers') }
  try {
    const services = buildServices({
      tokenStore: new MemoryTokenStore(),
      settingsStore: {
        deviceId: () => 'wdi10.abcdef0123456789abcdef0123456789',
        downloadPath: () => dir,
      },
      fileIndex: { upsert() {} },
      fetch: async (url, options) => {
        transportCalls.push({ url, options })
        return {
          ok: true,
          status: 200,
          headers: { get: (name) => String(name).toLowerCase() === 'content-length' ? '5' : '' },
          body: [Buffer.from('hello')],
        }
      },
    })

    const queued = await services.transfers.downloadUrl('f1', 'hello.bin', 'https://cdn.example/hello.bin')
    assert.strictEqual(queued.ok, true)
    const id = queued.value.id
    let snapshot = null
    for (let attempt = 0; attempt < 50; attempt += 1) {
      const list = await services.transfers.list()
      snapshot = list.value.entries.find((entry) => entry.id === id)
      if (snapshot && snapshot.state !== 'running' && snapshot.state !== 'queued') break
      await new Promise((resolve) => setTimeout(resolve, 5))
    }

    assert.strictEqual(snapshot.state, 'finished')
    assert.strictEqual(fs.readFileSync(path.join(dir, 'hello.bin'), 'utf8'), 'hello')
    assert.strictEqual(transportCalls.length, 1)
  } finally {
    global.fetch = previousFetch
    fs.rmSync(dir, { recursive: true, force: true })
  }
})

test('settings service routes persist preferences and clear local cache', async () => {
  const calls = []
  const runtimePreferences = []
  let prefs = { theme: 'dark', notifyDownloadComplete: true, downloadConcurrency: 3 }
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
    upsert() {},
    clear: () => calls.push(['clearCache']),
    cacheStats: () => ({ indexBytes: 0, thumbnailBytes: 0, totalBytes: 0 }),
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
    setDownloadConcurrency: (value) => { calls.push(['setDownloadConcurrency', value]); return value },
  }
  const services = buildServices({
    tokenStore: new MemoryTokenStore(),
    settingsStore,
    fileIndex,
    transferManager,
    applyRuntimePreference: (key, value) => runtimePreferences.push([key, value]),
  })

  assert.deepStrictEqual(runtimePreferences, [['theme', 'dark'], ['downloadConcurrency', 3]])
  assert.deepStrictEqual(calls, [['setDownloadConcurrency', 3]])

  assert.deepStrictEqual(await services.settings.get(), {
    ok: true,
    value: {
      preferences: { theme: 'dark', notifyDownloadComplete: true, downloadConcurrency: 3 },
      downloadPath: 'C:\\Downloads',
      cacheSize: { indexBytes: 0, thumbnailBytes: 0, totalBytes: 0 },
      version: '0.1.0',
    },
  })
  assert.deepStrictEqual(await services.settings.set('theme', 'light'), {
    ok: true,
    value: { preferences: { theme: 'light', notifyDownloadComplete: true, downloadConcurrency: 3 } },
  })
  assert.deepStrictEqual(await services.settings.set('downloadConcurrency', 5), {
    ok: true,
    value: { preferences: { theme: 'light', notifyDownloadComplete: true, downloadConcurrency: 5 } },
  })
  assert.deepStrictEqual(runtimePreferences, [
    ['theme', 'dark'],
    ['downloadConcurrency', 3],
    ['theme', 'light'],
    ['downloadConcurrency', 5],
  ])
  assert.deepStrictEqual(await services.settings.setMany({ notifyDownloadFail: false, downloadConcurrency: 1 }), {
    ok: true,
    value: { preferences: { theme: 'light', notifyDownloadComplete: true, notifyDownloadFail: false, downloadConcurrency: 1 } },
  })
  assert.deepStrictEqual(await services.settings.clearCache(), {
    ok: true,
    value: { cacheSize: { indexBytes: 0, thumbnailBytes: 0, totalBytes: 0 } },
  })
  assert.deepStrictEqual(calls, [
    ['setDownloadConcurrency', 3],
    ['setDownloadConcurrency', 5],
    ['setDownloadConcurrency', 1],
    ['clearCache'],
  ])
})

test('settings runtime preferences apply only after persistence succeeds', async () => {
  const runtimePreferences = []
  const services = buildServices({
    tokenStore: new MemoryTokenStore(),
    settingsStore: {
      deviceId: () => 'wdi10.abcdef0123456789abcdef0123456789',
      downloadPath: () => '',
      preferences: () => ({ theme: 'dark', downloadConcurrency: 3 }),
      setPreference: () => { throw new Error('settings write failed') },
    },
    fileIndex: { upsert() {} },
    transferManager: {
      listSnapshots: () => [], downloadUrl: () => '', uploadFile: () => '',
      pause() {}, resume() {}, cancel() {}, snapshot: () => ({}), setDownloadDirectory() {},
    },
    applyRuntimePreference: (key, value) => runtimePreferences.push([key, value]),
  })

  assert.deepStrictEqual(runtimePreferences, [['theme', 'dark'], ['downloadConcurrency', 3]])
  assert.deepStrictEqual(await services.settings.set('theme', 'light'), {
    ok: false,
    reason: 'settings write failed',
  })
  assert.deepStrictEqual(runtimePreferences, [['theme', 'dark'], ['downloadConcurrency', 3]])
})

test('settings service opens only mapped official pages', async () => {
  const opened = []
  const services = buildServices({
    tokenStore: new MemoryTokenStore(),
    settingsStore: { deviceId: () => 'wdi10.abcdef0123456789abcdef0123456789' },
    fileIndex: { upsert() {} },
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

test('service registry forwards only manager-owned revisioned transfer messages', () => {
  class FakeTransferManager extends EventEmitter {
    listSnapshots() { return [{ id: 't1', state: 'running' }] }
    downloadUrl() { return '' }
    uploadFile() { return '' }
    pause() {}
    resume() {}
    cancel() {}
    clearFinished() { return { cleared: 0 } }
    snapshot() { return {} }
    setDownloadDirectory() {}
  }
  const notifications = []
  const transferManager = new FakeTransferManager()
  buildServices({
    tokenStore: new MemoryTokenStore(),
    settingsStore: { deviceId: () => 'wdi10.abcdef0123456789abcdef0123456789' },
    fileIndex: { upsert() {} },
    transferManager,
    onTransferMessage: (message) => notifications.push(message),
  })

  transferManager.emit('entryChanged')
  transferManager.emit('entriesReset')
  transferManager.emit('transferMessage', {
    kind: 'delta', revision: 4, upserts: [{ id: 't1', state: 'running' }], removedIds: [],
  })

  assert.deepStrictEqual(notifications, [
    { kind: 'delta', revision: 4, upserts: [{ id: 't1', state: 'running' }], removedIds: [] },
  ])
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
    restart() { return { active: true } }
    loadSubtitle() { return { loaded: true, name: 'captions.srt' } }
    setSubtitleVisibility() { return { subtitle: { visible: true } } }
    setSubtitlePosition() { return { subtitle: { position: 100 } } }
    setSubtitleScale() { return { subtitle: { scale: 1 } } }
    audioTracks() { return [] }
    setAudioTrack() { return { audio: { selectedId: 1 } } }
    setAudioDelay() { return { audio: { delay: 0 } } }
    setHardwareAcceleration() { return { hardwareAcceleration: true } }
    renderFrame() { return { width: 1, height: 1, format: 'rgb0', pixels: Buffer.alloc(4) } }
    probeSharedFrameBuffer(buffer) { return { supported: buffer instanceof SharedArrayBuffer } }
  }
  const notifications = []
  const playerService = new FakePlayerService()
  buildServices({
    tokenStore: new MemoryTokenStore(),
    settingsStore: { deviceId: () => 'wdi10.abcdef0123456789abcdef0123456789' },
    fileIndex: { upsert() {} },
    playerService,
    onPlayerEvent: (event) => notifications.push(event),
  })

  playerService.emit('event', { type: 'frame-ready' })

  assert.deepStrictEqual(notifications, [{ type: 'frame-ready' }])
})

test('service registry exposes bounded media controls and keeps subtitle path loading internal', async () => {
  class FakePlayerService extends EventEmitter {
    restart(url, meta) { return { url, meta } }
    loadSubtitle(filePath) { return { loaded: true, name: path.basename(filePath) } }
    setSubtitleVisibility(value) { return { visible: value } }
    setSubtitlePosition(value) { return { position: value } }
    setSubtitleScale(value) { return { scale: value } }
    audioTracks() { return [{ id: 1, selected: true }] }
    setAudioTrack(value) { return { selectedId: value } }
    setAudioDelay(value) { return { delay: value } }
    setHardwareAcceleration(value) { return { hardwareAcceleration: value } }
  }
  const services = buildServices({
    tokenStore: new MemoryTokenStore(),
    settingsStore: { deviceId: () => 'wdi10.abcdef0123456789abcdef0123456789' },
    fileIndex: { upsert() {} },
    transferManager: {
      listSnapshots: () => [], downloadUrl() {}, uploadFile() {}, pause() {}, resume() {}, cancel() {}, snapshot() {}, setDownloadDirectory() {},
    },
    playerService: new FakePlayerService(),
  })
  assert.strictEqual((await services.player.restart('u', { fileId: 'f1' })).ok, true)
  assert.deepStrictEqual(await services.player.setAudioDelay(0.1), { ok: true, value: { delay: 0.1 } })
  assert.deepStrictEqual(await services.player.setHardwareAcceleration(false), { ok: true, value: { hardwareAcceleration: false } })
  assert.deepStrictEqual(await services.player.loadSubtitle('C:\\private\\captions.srt'), { ok: true, value: { loaded: true, name: 'captions.srt' } })
})
