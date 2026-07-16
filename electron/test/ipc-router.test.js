const test = require('node:test')
const assert = require('node:assert')
const { EventEmitter } = require('node:events')
const {
  dispatch,
  runProviderLogin,
  isOAuthRedirect,
  isHttpsNavigation,
  mediaViewerResizeBounds,
  mediaViewerPayload,
  mediaViewerUrl,
  openMediaViewer,
  loadSubtitleFromDialog,
  loadCloudSubtitleFromDrive,
  createMediaPlayerOwnerTracker,
  isMediaViewerWindow,
  setMediaViewerAlwaysOnTop,
  createCloudTaskFromTorrent,
  queueUploadSelectionFromDialog,
  broadcastTransferMessage,
} = require('../main/ipc')
const { SERVICE_REGISTRY_CREATE_TORRENT, SERVICE_REGISTRY_QUEUE_UPLOAD_SELECTION } = require('../services')

// Locks the pikpak.invoke router contract that Phase 1 grows with real routes.
// Dispatch is pure (no Electron needed): the registry is passed in, so these
// tests run under plain `node --test` without launching the app.

test('known route forwards args and returns its resolved value', async () => {
  const services = { auth: { whoami: async (u) => ({ ok: true, user: u }) } }
  const res = await dispatch(services, 'auth', 'whoami', ['bob'])
  assert.deepStrictEqual(res, { ok: true, user: 'bob' })
})

test('unknown route returns structured ok:false', async () => {
  const res = await dispatch({}, 'nope', 'missing', [])
  assert.strictEqual(res.ok, false)
  assert.match(res.reason, /unknown route nope\.missing/)
})

test('unknown method on a known module returns ok:false', async () => {
  const res = await dispatch({ auth: {} }, 'auth', 'missing', [])
  assert.strictEqual(res.ok, false)
  assert.match(res.reason, /unknown route auth\.missing/)
})

test('transfer deltas are broadcast unchanged to every live window', () => {
  const sent = []
  const liveWindow = (name) => ({
    isDestroyed: () => false,
    webContents: { send: (channel, message) => sent.push({ name, channel, message }) },
  })
  const destroyed = {
    isDestroyed: () => true,
    webContents: { send: () => assert.fail('destroyed window must not receive transfer messages') },
  }
  const message = { kind: 'delta', revision: 7, upserts: [{ id: 'task-1', done: 42 }], removedIds: [] }

  broadcastTransferMessage([liveWindow('first'), destroyed, liveWindow('second')], message)

  assert.deepStrictEqual(sent, [
    { name: 'first', channel: 'pikpak:transfer-message', message },
    { name: 'second', channel: 'pikpak:transfer-message', message },
  ])
})

test('generic Renderer RPC cannot call Main-only provider attempt methods', async () => {
  let calls = 0
  const auth = {}
  for (const method of [
    'startGoogleLogin',
    'completeGoogleLogin',
    'startProviderLogin',
    'completeProviderLogin',
    'cancelProviderLogin',
  ]) {
    auth[method] = async () => { calls += 1; return { ok: true } }
    const result = await dispatch({ auth }, 'auth', method, [])
    assert.strictEqual(result.ok, false)
    assert.match(result.reason, new RegExp(`unknown route auth\\.${method}`))
  }
  assert.strictEqual(calls, 0)
})

test('generic Renderer RPC cannot pass a subtitle path to player service', async () => {
  let calls = 0
  const services = { player: { loadSubtitle: async () => { calls += 1; return { ok: true } } } }
  const result = await dispatch(services, 'player', 'loadSubtitle', ['C:\\private\\secret.srt'])
  assert.strictEqual(result.ok, false)
  assert.match(result.reason, /unknown route player\.loadSubtitle/)
  assert.strictEqual(calls, 0)
})

test('generic Renderer RPC cannot invoke Main-only cloud subtitle loading', async () => {
  let calls = 0
  const services = { player: { loadCloudSubtitle: async () => { calls += 1; return { ok: true } } } }
  const result = await dispatch(services, 'player', 'loadCloudSubtitle', ['subtitle-id', 'captions.srt', 'media-id'])
  assert.strictEqual(result.ok, false)
  assert.match(result.reason, /unknown route player\.loadCloudSubtitle/)
  assert.strictEqual(calls, 0)
})

test('generic Renderer RPC cannot pick or queue a local upload path', async () => {
  let calls = 0
  const transfers = {
    pickUploadFile: async () => { calls += 1 },
    uploadFile: async () => { calls += 1 },
  }
  for (const method of ['pickUploadFile', 'uploadFile']) {
    const result = await dispatch({ transfers }, 'transfers', method, ['local-path'])
    assert.strictEqual(result.ok, false)
    assert.match(result.reason, new RegExp(`unknown route transfers\\.${method}`))
  }
  assert.strictEqual(calls, 0)
})

test('dedicated upload IPC delegates only kind, parent and sender context to the Symbol owner', async () => {
  const calls = []
  const services = {}
  Object.defineProperty(services, SERVICE_REGISTRY_QUEUE_UPLOAD_SELECTION, {
    value: async (...args) => {
      calls.push(args)
      return { ok: true, value: { kind: args[0], canceled: true } }
    },
  })
  const sender = { isDestroyed: () => false }
  const parentWindow = {}
  const result = await queueUploadSelectionFromDialog(
    { sender },
    'files',
    ' parent ',
    services,
    () => parentWindow
  )

  assert.deepStrictEqual(result, { ok: true, value: { kind: 'files', canceled: true } })
  assert.deepStrictEqual(calls, [['files', ' parent ', { sender, parentWindow }]])
  assert.doesNotMatch(JSON.stringify(result), /path|file:\/\//i)
})

test('cloud subtitle loading is sender-scoped, bounded and path-free', async () => {
  const calls = []
  const services = { player: { loadCloudSubtitle: async (...args) => {
    calls.push(args)
    return { ok: true, value: { loaded: true, name: 'captions.srt' } }
  } } }
  const win = { _pikpakMediaViewer: true, isDestroyed: () => false }
  const result = await loadCloudSubtitleFromDrive(win, services, ' subtitle-id ', ' captions.srt ', ' media-id ')
  assert.deepStrictEqual(calls, [['subtitle-id', 'captions.srt', 'media-id']])
  assert.deepStrictEqual(result, { ok: true, value: { loaded: true, name: 'captions.srt' } })
  assert.doesNotMatch(JSON.stringify(result), /https?:|AppData|\\Temp/)

  for (const args of [
    ['', 'captions.srt', 'media-id'],
    ['subtitle-id', '../captions.srt', 'media-id'],
    ['subtitle-id', 'captions.txt', 'media-id'],
    ['subtitle-id', 'captions.srt', ''],
  ]) {
    const invalid = await loadCloudSubtitleFromDrive(win, services, ...args)
    assert.strictEqual(invalid.ok, false)
  }
  const rejected = await loadCloudSubtitleFromDrive(
    { _pikpakMediaViewer: false, isDestroyed: () => false },
    services,
    'subtitle-id',
    'captions.srt',
    'media-id'
  )
  assert.strictEqual(rejected.ok, false)
  assert.strictEqual(calls.length, 1)
})

test('subtitle dialog is Main-owned and returns no absolute path', async () => {
  let receivedPath = ''
  const services = { player: { loadSubtitle: async (filePath) => {
    receivedPath = filePath
    return { ok: true, value: { loaded: true, name: 'captions.srt' } }
  } } }
  const dialog = { showOpenDialog: async () => ({ canceled: false, filePaths: ['C:\\private\\captions.srt'] }) }
  const win = { _pikpakMediaViewer: true, isDestroyed: () => false }
  const result = await loadSubtitleFromDialog(win, dialog, services)
  assert.strictEqual(receivedPath, 'C:\\private\\captions.srt')
  assert.deepStrictEqual(result, { ok: true, value: { loaded: true, name: 'captions.srt' } })
  assert.doesNotMatch(JSON.stringify(result), /C:\\\\private/)

  const cancelled = await loadSubtitleFromDialog(win, { showOpenDialog: async () => ({ canceled: true }) }, services)
  assert.deepStrictEqual(cancelled, { ok: true, value: { cancelled: true } })

  const unsupported = await loadSubtitleFromDialog(
    win,
    { showOpenDialog: async () => ({ canceled: false, filePaths: ['C:\\private\\captions.txt'] }) },
    services
  )
  assert.deepStrictEqual(unsupported, { ok: false, reason: 'unsupported subtitle format' })

  const pickerFailure = await loadSubtitleFromDialog(
    win,
    { showOpenDialog: async () => { throw new Error('dialog failed') } },
    services
  )
  assert.deepStrictEqual(pickerFailure, { ok: false, reason: 'subtitle picker failed' })

  const sanitizedFailure = await loadSubtitleFromDialog(
    win,
    { showOpenDialog: async () => ({ canceled: false, filePaths: ['C:\\private\\captions.srt'] }) },
    { player: { loadSubtitle: async () => ({ ok: false, reason: 'C:\\private\\captions.srt was rejected' }) } }
  )
  assert.deepStrictEqual(sanitizedFailure, { ok: false, reason: 'subtitle file was rejected' })

  let pickerCalls = 0
  const rejected = await loadSubtitleFromDialog(
    { _pikpakMediaViewer: false, isDestroyed: () => false },
    { showOpenDialog: async () => { pickerCalls += 1; return { canceled: true } } },
    services
  )
  assert.strictEqual(rejected.ok, false)
  assert.strictEqual(pickerCalls, 0)
})

test('Torrent picker keeps local path and bytes in Main and creates from the derived magnet', async () => {
  const info = Buffer.from('d6:lengthi1e4:name4:test12:piece lengthi16384e6:pieces20:12345678901234567890e')
  const content = Buffer.concat([Buffer.from('d4:info'), info, Buffer.from('e')])
  const calls = []
  const services = {}
  Object.defineProperty(services, SERVICE_REGISTRY_CREATE_TORRENT, {
    value: async (...args) => {
      calls.push(args)
      return { ok: true, value: { total: 1, attempted: 1, succeeded: 1, failed: 0, failedLines: [], unattemptedLines: [] } }
    },
  })
  const result = await createCloudTaskFromTorrent(
    null,
    { showOpenDialog: async () => ({ canceled: false, filePaths: ['C:\\private\\sample.torrent'] }) },
    services,
    'folder-1',
    {
      stat: async () => ({ size: content.length, isFile: () => true }),
      readFile: async () => content,
    }
  )
  assert.strictEqual(result.ok, true)
  assert.match(calls[0][0], /^magnet:\?xt=urn:btih:[a-f0-9]{40}$/)
  assert.strictEqual(calls[0][1], 'folder-1')
  assert.doesNotMatch(JSON.stringify(result), /private|sample\.torrent|magnet:/)

  const cancelled = await createCloudTaskFromTorrent(
    null,
    { showOpenDialog: async () => ({ canceled: true }) },
    services
  )
  assert.deepStrictEqual(cancelled, { ok: true, value: { cancelled: true } })
})

test('Torrent picker rejects invalid selections without exposing their paths', async () => {
  const wrongExtension = await createCloudTaskFromTorrent(
    null,
    { showOpenDialog: async () => ({ canceled: false, filePaths: ['C:\\private\\secret.txt'] }) },
    {},
    '',
    {}
  )
  assert.strictEqual(wrongExtension.code, 'torrent_extension_invalid')
  assert.doesNotMatch(JSON.stringify(wrongExtension), /private|secret\.txt/)

  const malformed = await createCloudTaskFromTorrent(
    null,
    { showOpenDialog: async () => ({ canceled: false, filePaths: ['C:\\private\\secret.torrent'] }) },
    {},
    '',
    {
      stat: async () => ({ size: 3, isFile: () => true }),
      readFile: async () => Buffer.from('bad'),
    }
  )
  assert.strictEqual(malformed.ok, false)
  assert.doesNotMatch(JSON.stringify(malformed), /private|secret\.torrent/)
})

test('always-on-top operates only on the sender media window', () => {
  const calls = []
  const win = {
    _pikpakMediaViewer: true,
    isDestroyed: () => false,
    setAlwaysOnTop: (enabled) => calls.push(enabled),
    isAlwaysOnTop: () => calls.at(-1),
  }
  assert.deepStrictEqual(setMediaViewerAlwaysOnTop(win, true), { ok: true, value: { enabled: true } })
  assert.deepStrictEqual(setMediaViewerAlwaysOnTop(win, false), { ok: true, value: { enabled: false } })
  assert.deepStrictEqual(calls, [true, false])
  assert.strictEqual(setMediaViewerAlwaysOnTop(null, true).ok, false)
  assert.strictEqual(setMediaViewerAlwaysOnTop({ isDestroyed: () => false }, true).ok, false)
  assert.strictEqual(setMediaViewerAlwaysOnTop({ _pikpakMediaViewer: true, isDestroyed: () => true }, true).ok, false)
  assert.deepStrictEqual(setMediaViewerAlwaysOnTop({
    _pikpakMediaViewer: true,
    isDestroyed: () => false,
    setAlwaysOnTop: () => { throw new Error('window failure') },
  }, true), { ok: false, reason: 'could not change always-on-top state' })
  assert.strictEqual(isMediaViewerWindow(win), true)
})

test('a thrown handler error is normalized to ok:false, not rethrown', async () => {
  const services = { bad: { boom: async () => { throw new Error('kaboom') } } }
  const res = await dispatch(services, 'bad', 'boom', [])
  assert.strictEqual(res.ok, false)
  assert.strictEqual(res.reason, 'kaboom')
})

test('a thrown non-Error value is stringified, never swallowed silently', async () => {
  const services = { bad: { boom: async () => { throw 'string error' } } }
  const res = await dispatch(services, 'bad', 'boom', [])
  assert.strictEqual(res.ok, false)
  assert.strictEqual(res.reason, 'string error')
})

test('OAuth redirect matcher only accepts the configured callback origin and path', () => {
  assert.strictEqual(
    isOAuthRedirect('https://local.mypikpak.com/auth?code=abc&state=good', 'https://local.mypikpak.com/auth'),
    true
  )
  assert.strictEqual(
    isOAuthRedirect('https://local.mypikpak.com/other?code=abc', 'https://local.mypikpak.com/auth'),
    false
  )
  assert.strictEqual(
    isOAuthRedirect('https://example.com/auth?code=abc', 'https://local.mypikpak.com/auth'),
    false
  )
})

test('OAuth popup only reuses the window for HTTPS navigation targets', () => {
  assert.strictEqual(isHttpsNavigation('https://accounts.google.com/signin'), true)
  assert.strictEqual(isHttpsNavigation('http://accounts.google.com/signin'), false)
  assert.strictEqual(isHttpsNavigation('mailto:support@example.com'), false)
  assert.strictEqual(isHttpsNavigation('not a url'), false)
})

test('OAuth popup rejects an insecure initial provider URI before opening a window', async () => {
  let cancelCalls = 0
  class ForbiddenWindow {
    constructor() { throw new Error('window must not open') }
  }
  const services = {
    auth: {
      startProviderLogin: async () => ({
        ok: true,
        value: {
          attemptId: 'attempt-1',
          uri: 'http://provider.example/authorize',
          redirectUri: 'https://local.mypikpak.com/auth',
        },
      }),
      cancelProviderLogin: async () => { cancelCalls += 1; return { ok: true } },
    },
  }
  const result = await runProviderLogin(services, null, 'google', ForbiddenWindow)
  assert.deepStrictEqual(result, {
    ok: false,
    reason: 'provider login URI is invalid',
    code: 'oauth_invalid_uri',
  })
  assert.strictEqual(cancelCalls, 1)
})

test('OAuth popup blocks an HTTP navigation downgrade and cancels the attempt', async () => {
  let cancelCalls = 0
  let prevented = false
  class DowngradeWindow extends EventEmitter {
    constructor() {
      super()
      this.destroyed = false
      this.webContents = new EventEmitter()
      this.webContents.setWindowOpenHandler = () => ({ action: 'deny' })
    }

    isDestroyed() { return this.destroyed }

    close() {
      this.destroyed = true
      this.emit('closed')
    }

    async loadURL() {
      setImmediate(() => {
        this.webContents.emit('will-navigate', {
          preventDefault() { prevented = true },
        }, 'http://provider.example/downgrade')
      })
    }
  }
  const services = {
    auth: {
      startProviderLogin: async () => ({
        ok: true,
        value: {
          attemptId: 'attempt-1',
          uri: 'https://provider.example/authorize',
          redirectUri: 'https://local.mypikpak.com/auth',
        },
      }),
      completeProviderLogin: async () => { throw new Error('must not complete') },
      cancelProviderLogin: async () => { cancelCalls += 1; return { ok: true } },
    },
  }
  const result = await runProviderLogin(services, null, 'google', DowngradeWindow)
  assert.deepStrictEqual(result, {
    ok: false,
    reason: 'provider navigation was blocked',
    code: 'oauth_navigation_blocked',
  })
  assert.strictEqual(prevented, true)
  assert.strictEqual(cancelCalls, 1)
})

test('duplicate OAuth redirect events complete one provider attempt only once', async () => {
  let completeCalls = 0
  let windowOptions = null
  class FakeWindow extends EventEmitter {
    constructor(options) {
      super()
      windowOptions = options
      this.destroyed = false
      this.webContents = new EventEmitter()
      this.webContents.setWindowOpenHandler = () => {}
    }

    isDestroyed() { return this.destroyed }

    close() {
      this.destroyed = true
      this.emit('closed')
    }

    async loadURL() {
      const callback = 'https://local.mypikpak.com/auth?code=provider-code&state=state-1'
      setImmediate(() => {
        this.webContents.emit('will-redirect', { preventDefault() {} }, callback)
        this.webContents.emit('did-navigate', {}, callback)
      })
    }
  }
  const services = {
    auth: {
      startProviderLogin: async (method) => {
        assert.strictEqual(method, 'google')
        return ({
        ok: true,
        value: {
          attemptId: 'attempt-1',
          uri: 'https://provider.example/authorize',
          redirectUri: 'https://local.mypikpak.com/auth',
          title: 'Google Login',
        },
        })
      },
      completeProviderLogin: async (_url, attemptId) => {
        completeCalls += 1
        assert.strictEqual(attemptId, 'attempt-1')
        return { ok: true, value: { signedIn: true } }
      },
      cancelProviderLogin: async () => ({ ok: true }),
    },
  }

  const result = await runProviderLogin(services, null, 'google', FakeWindow)
  assert.deepStrictEqual(result, { ok: true, value: { signedIn: true } })
  assert.strictEqual(completeCalls, 1)
  assert.strictEqual(windowOptions.title, 'Google Login')
})

test('media viewer payload accepts only image and video files', () => {
  const imagePayload = mediaViewerPayload({
    id: 'img1',
    name: 'Photo.png',
    mimeType: 'image/png',
    size: '42',
  })
  assert.deepStrictEqual(imagePayload, {
    id: 'img1',
    name: 'Photo.png',
    mimeType: 'image/png',
    mediaType: 'image',
    size: 42,
    duration: 0,
    thumbnailUrl: '',
    index: 0,
    playlist: [{
      id: 'img1',
      name: 'Photo.png',
      mimeType: 'image/png',
      mediaType: 'image',
      size: 42,
      duration: 0,
      thumbnailUrl: '',
    }],
  })
  const videoPayload = mediaViewerPayload({
    id: 'v1',
    name: 'Movie.mkv',
    mimeType: '',
    durationSec: 12,
  })
  assert.deepStrictEqual(videoPayload, {
    id: 'v1',
    name: 'Movie.mkv',
    mimeType: '',
    mediaType: 'video',
    size: 0,
    duration: 12,
    thumbnailUrl: '',
    index: 0,
    playlist: [{
      id: 'v1',
      name: 'Movie.mkv',
      mimeType: '',
      mediaType: 'video',
      size: 0,
      duration: 12,
      thumbnailUrl: '',
    }],
  })
  assert.strictEqual(mediaViewerPayload({ id: 'doc1', name: 'Doc.pdf', mimeType: 'application/pdf' }), null)
  assert.strictEqual(mediaViewerPayload({ name: 'No id', mimeType: 'video/mp4' }), null)
})

test('media viewer payload keeps a de-duplicated gallery playlist and current index', () => {
  const payload = mediaViewerPayload(
    { id: 'v2', name: 'B.mp4', mimeType: 'video/mp4' },
    [
      { id: 'i1', name: 'A.jpg', mimeType: 'image/jpeg', thumbnailUrl: 'https://thumb/a' },
      { id: 'v2', name: 'B.mp4', mimeType: 'video/mp4' },
      { id: 'v2', name: 'B copy.mp4', mimeType: 'video/mp4' },
      { id: 'x1', name: 'Doc.pdf', mimeType: 'application/pdf' },
    ]
  )
  assert.strictEqual(payload.index, 1)
  assert.deepStrictEqual(payload.playlist.map((item) => item.id), ['i1', 'v2'])
  assert.strictEqual(payload.playlist[0].mediaType, 'image')
  assert.strictEqual(payload.playlist[0].thumbnailUrl, 'https://thumb/a')
})

test('media viewer URL carries encoded payload to renderer page', () => {
  const url = mediaViewerUrl({ id: 'v1', name: 'Movie.mp4', mimeType: 'video/mp4', mediaType: 'video' })
  assert.match(url, /^pikpak:\/\/app\/media-viewer\.html\?media=/)
  const payload = JSON.parse(new URL(url).searchParams.get('media'))
  assert.strictEqual(payload.id, 'v1')
  assert.strictEqual(payload.mediaType, 'video')
})

test('media viewer window uses hidden native titlebar controls and an isolated preload', async () => {
  let options
  let instance
  class FakeWindow extends EventEmitter {
    constructor(value) {
      super()
      instance = this
      options = value
      this.webContents = { setWindowOpenHandler: (handler) => { this.windowHandler = handler } }
    }
    async loadURL(url) { this.url = url }
  }

  const result = await openMediaViewer(null, {
    id: 'i1',
    name: 'Photo.jpg',
    mimeType: 'image/jpeg',
  }, [], FakeWindow)
  assert.deepStrictEqual(result, { ok: true, value: { mediaType: 'image' } })
  assert.strictEqual(options.titleBarStyle, 'hidden')
  assert.deepStrictEqual(options.titleBarOverlay, {
    color: '#000000',
    symbolColor: '#ffffff',
    height: 48,
  })
  assert.strictEqual(options.webPreferences.contextIsolation, true)
  assert.strictEqual(options.webPreferences.nodeIntegration, false)
  assert.strictEqual(options.webPreferences.sandbox, true)
  assert.strictEqual(instance._pikpakMediaViewer, true)
  assert.deepStrictEqual(instance.windowHandler(), { action: 'deny' })
})

test('media player ownership follows the latest successful viewer start and closes only its owner', () => {
  const tracker = createMediaPlayerOwnerTracker()
  const first = { _pikpakMediaViewer: true, isDestroyed: () => false }
  const second = { _pikpakMediaViewer: true, isDestroyed: () => false }
  const workspace = { _pikpakMediaViewer: false, isDestroyed: () => false }

  tracker.observe(first, 'player', 'start', { ok: true })
  tracker.observe(workspace, 'player', 'start', { ok: true })
  assert.strictEqual(tracker.release(workspace), false)

  tracker.observe(second, 'player', 'start', { ok: true })
  assert.strictEqual(tracker.release(first), false, 'an older viewer cannot stop the latest owner')
  assert.strictEqual(tracker.release(second), true)
  assert.strictEqual(tracker.release(second), false)

  tracker.observe(first, 'player', 'start', { ok: false })
  assert.strictEqual(tracker.release(first), false, 'a failed start never acquires ownership')
  tracker.observe(first, 'player', 'restart', { ok: true })
  tracker.observe(first, 'player', 'stop', { ok: true })
  assert.strictEqual(tracker.release(first), false, 'an explicit successful stop clears ownership')
})

test('media viewer close delegates lifecycle cleanup regardless of its initial media type', async () => {
  let instance
  const closed = []
  class FakeWindow extends EventEmitter {
    constructor() {
      super()
      instance = this
      this.webContents = { setWindowOpenHandler() {} }
    }
    async loadURL() {}
  }

  await openMediaViewer(null, {
    id: 'i1',
    name: 'Photo.jpg',
    mimeType: 'image/jpeg',
  }, [], FakeWindow, (win) => closed.push(win))
  instance.emit('closed')
  assert.deepStrictEqual(closed, [instance])
})

test('media viewer resize matches image size while staying on screen', () => {
  const ipc = require('node:fs').readFileSync(require('node:path').join(__dirname, '..', 'main', 'ipc.js'), 'utf8')
  assert.match(ipc, /win\.setContentSize\(bounds\.width, bounds\.height\)/)
  assert.deepStrictEqual(mediaViewerResizeBounds({ width: 800, height: 600 }, { width: 1920, height: 1080 }), {
    width: 800,
    height: 600,
    clamped: false,
  })
  assert.deepStrictEqual(mediaViewerResizeBounds({ width: 5000, height: 3000 }, { width: 1920, height: 1080 }), {
    width: 1888,
    height: 1048,
    clamped: true,
  })
  assert.strictEqual(mediaViewerResizeBounds({ width: 0, height: 300 }), null)
})
