const test = require('node:test')
const assert = require('node:assert')
const { EventEmitter } = require('node:events')
const {
  CAPTCHA_CALLBACK,
  CaptchaCoordinator,
  appendChallengeParams,
  parseCaptchaCallback,
} = require('../main/captcha-coordinator')

test('challenge params use an HTTPS start and the fixed callback', () => {
  const value = appendChallengeParams('https://captcha.example/challenge?x=1', 'state-1')
  const url = new URL(value)
  assert.strictEqual(url.searchParams.get('redirect_uri'), CAPTCHA_CALLBACK)
  assert.strictEqual(url.searchParams.get('state'), 'state-1')
  assert.throws(() => appendChallengeParams('http://captcha.example/challenge', 'state-1'), error => error.code === 'captcha_invalid_response')
})

test('callback requires exact protocol, host, path, state, token, and positive expiry', () => {
  const valid = 'pikpak://app/captcha-callback.html?state=s1&captcha_token=ctok&expires_in=300'
  assert.deepStrictEqual(parseCaptchaCallback(valid, 's1'), { captchaToken: 'ctok', expiresIn: 300 })
  assert.throws(
    () => parseCaptchaCallback(valid.replace('state=s1', 'state=other'), 's1'),
    error => error.code === 'captcha_state_mismatch'
  )
  for (const invalid of [
    'pikpak://other/captcha-callback.html?state=s1&captcha_token=t&expires_in=1',
    'pikpak://app/other.html?state=s1&captcha_token=t&expires_in=1',
    'https://app/captcha-callback.html?state=s1&captcha_token=t&expires_in=1',
    'pikpak://app/captcha-callback.html?state=s1&expires_in=1',
    'pikpak://app/captcha-callback.html?state=s1&captcha_token=t&expires_in=0',
  ]) {
    assert.throws(() => parseCaptchaCallback(invalid, 's1'), error => error.code === 'captcha_invalid_response')
  }
})

test('same-key requests share one init and one challenge promise', async () => {
  let release
  let initCalls = 0
  let challengeCalls = 0
  const gate = new Promise(resolve => { release = resolve })
  const coordinator = new CaptchaCoordinator({
    challengeRunner: async (url, { state }) => {
      challengeCalls += 1
      await gate
      const target = new URL(url)
      assert.strictEqual(target.searchParams.get('redirect_uri'), CAPTCHA_CALLBACK)
      return `pikpak://app/captcha-callback.html?state=${state}&captcha_token=joined&expires_in=60`
    },
  })
  const init = async () => {
    initCalls += 1
    return { url: 'https://captcha.example/challenge' }
  }

  const first = coordinator.request({ key: 'same', init })
  const second = coordinator.request({ key: 'same', init })
  assert.strictEqual(first, second)
  await Promise.resolve()
  release()

  const [a, b] = await Promise.all([first, second])
  assert.deepStrictEqual(a, { captchaToken: 'joined', expiresIn: 60 })
  assert.deepStrictEqual(b, a)
  assert.strictEqual(initCalls, 1)
  assert.strictEqual(challengeCalls, 1)
})

test('different keys run FIFO with at most one active init/challenge', async () => {
  const releases = []
  const order = []
  let active = 0
  let maxActive = 0
  const coordinator = new CaptchaCoordinator()
  const makeInit = key => async () => {
    order.push(key)
    active += 1
    maxActive = Math.max(maxActive, active)
    await new Promise(resolve => releases.push(resolve))
    active -= 1
    return { captchaToken: `token-${key}`, expiresIn: 30 }
  }

  const first = coordinator.request({ key: 'a', init: makeInit('a') })
  const second = coordinator.request({ key: 'b', init: makeInit('b') })
  await Promise.resolve()
  assert.deepStrictEqual(order, ['a'])
  releases.shift()()
  await first
  await new Promise(resolve => setImmediate(resolve))
  assert.deepStrictEqual(order, ['a', 'b'])
  releases.shift()()
  await second
  assert.strictEqual(maxActive, 1)
})

test('reset rejects active and queued work and ignores a late result', async () => {
  let release
  const gate = new Promise(resolve => { release = resolve })
  const coordinator = new CaptchaCoordinator()
  const active = coordinator.request({
    key: 'active',
    init: async () => {
      await gate
      return { captchaToken: 'late', expiresIn: 30 }
    },
  })
  const queued = coordinator.request({
    key: 'queued',
    init: async () => ({ captchaToken: 'never', expiresIn: 30 }),
  })

  coordinator.reset()
  await assert.rejects(active, error => error.code === 'auth_session_changed')
  await assert.rejects(queued, error => error.code === 'auth_session_changed')
  release()
  await new Promise(resolve => setImmediate(resolve))

  const fresh = await coordinator.request({
    key: 'active',
    init: async () => ({ captchaToken: 'fresh', expiresIn: 30 }),
  })
  assert.strictEqual(fresh.captchaToken, 'fresh')
})

test('challenge BrowserWindow is sandboxed, isolated, and denies downloads and popups', async () => {
  let windowOptions
  let popupDecision
  let downloadPrevented = false
  class FakeBrowserWindow extends EventEmitter {
    constructor(options) {
      super()
      windowOptions = options
      this.destroyed = false
      this.webContents = new EventEmitter()
      this.webContents.session = new EventEmitter()
      this.webContents.setWindowOpenHandler = handler => { popupDecision = handler({ url: 'https://popup.example' }) }
    }

    isDestroyed() { return this.destroyed }

    close() {
      this.destroyed = true
      this.emit('closed')
    }

    async loadURL(url) {
      this.webContents.session.emit('will-download', {
        preventDefault() { downloadPrevented = true },
      })
      const state = new URL(url).searchParams.get('state')
      setImmediate(() => {
        this.webContents.emit(
          'will-redirect',
          { preventDefault() {} },
          `pikpak://app/captcha-callback.html?state=${state}&captcha_token=window-token&expires_in=90`
        )
      })
    }
  }

  const coordinator = new CaptchaCoordinator({ BrowserWindow: FakeBrowserWindow })
  const result = await coordinator.request({
    key: 'window',
    init: async () => ({ url: 'https://captcha.example/challenge' }),
  })

  assert.deepStrictEqual(result, { captchaToken: 'window-token', expiresIn: 90 })
  assert.strictEqual(windowOptions.webPreferences.contextIsolation, true)
  assert.strictEqual(windowOptions.webPreferences.nodeIntegration, false)
  assert.strictEqual(windowOptions.webPreferences.sandbox, true)
  assert.match(windowOptions.webPreferences.partition, /^pikpak-captcha-[0-9a-f]{32}$/)
  assert.deepStrictEqual(popupDecision, { action: 'deny' })
  assert.strictEqual(downloadPrevented, true)
})

test('challenge BrowserWindow rejects an HTTP navigation downgrade', async () => {
  let prevented = false
  class DowngradeBrowserWindow extends EventEmitter {
    constructor() {
      super()
      this.destroyed = false
      this.webContents = new EventEmitter()
      this.webContents.session = new EventEmitter()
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
        }, 'http://captcha.example/downgrade')
      })
    }
  }

  const coordinator = new CaptchaCoordinator({ BrowserWindow: DowngradeBrowserWindow })
  await assert.rejects(
    coordinator.request({
      key: 'downgrade',
      init: async () => ({ url: 'https://captcha.example/challenge' }),
    }),
    error => error.code === 'captcha_invalid_response'
  )
  assert.strictEqual(prevented, true)
})

test('closing the challenge returns captcha_cancelled and a later attempt can start', async () => {
  class ClosingBrowserWindow extends EventEmitter {
    constructor() {
      super()
      this.destroyed = false
      this.webContents = new EventEmitter()
      this.webContents.session = new EventEmitter()
      this.webContents.setWindowOpenHandler = () => {}
    }

    isDestroyed() { return this.destroyed }

    close() {
      this.destroyed = true
      this.emit('closed')
    }

    async loadURL() {
      setImmediate(() => this.emit('closed'))
    }
  }

  const coordinator = new CaptchaCoordinator({ BrowserWindow: ClosingBrowserWindow })
  await assert.rejects(
    coordinator.request({
      key: 'cancelled',
      init: async () => ({ url: 'https://captcha.example/challenge' }),
    }),
    error => error.code === 'captcha_cancelled'
  )
  const next = await coordinator.request({
    key: 'cancelled',
    init: async () => ({ captchaToken: 'fresh', expiresIn: 30 }),
  })
  assert.strictEqual(next.captchaToken, 'fresh')
})
