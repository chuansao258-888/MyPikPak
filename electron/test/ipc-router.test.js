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
} = require('../main/ipc')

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
