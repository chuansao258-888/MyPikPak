'use strict'

const crypto = require('node:crypto')

const CAPTCHA_CALLBACK = 'pikpak://app/captcha-callback.html'

function captchaError(code, message = code) {
  const error = new Error(message)
  error.code = code
  return error
}

function appendChallengeParams(value, state) {
  let url
  try {
    url = new URL(value)
  } catch {
    throw captchaError('captcha_invalid_response')
  }
  if (url.protocol !== 'https:') throw captchaError('captcha_invalid_response')
  url.searchParams.set('redirect_uri', CAPTCHA_CALLBACK)
  url.searchParams.set('state', state)
  return url.toString()
}

function constantTimeEqual(left, right) {
  const a = crypto.createHash('sha256').update(String(left || '')).digest()
  const b = crypto.createHash('sha256').update(String(right || '')).digest()
  return crypto.timingSafeEqual(a, b)
}

function isCaptchaCallback(value) {
  try {
    const url = new URL(value)
    return url.protocol === 'pikpak:' &&
      url.hostname === 'app' &&
      url.pathname === '/captcha-callback.html'
  } catch {
    return false
  }
}

function parseCaptchaCallback(value, expectedState) {
  let url
  try {
    url = new URL(value)
  } catch {
    throw captchaError('captcha_invalid_response')
  }
  if (!isCaptchaCallback(url.toString())) throw captchaError('captcha_invalid_response')
  if (!constantTimeEqual(url.searchParams.get('state'), expectedState)) {
    throw captchaError('captcha_state_mismatch')
  }
  const captchaToken = url.searchParams.get('captcha_token') || ''
  const expiresText = url.searchParams.get('expires_in') || ''
  const expiresIn = Number(expiresText)
  if (!captchaToken || !/^\d+$/.test(expiresText) || !Number.isSafeInteger(expiresIn) || expiresIn <= 0) {
    throw captchaError('captcha_invalid_response')
  }
  return { captchaToken, expiresIn }
}

function normalizeCaptchaError(error) {
  const allowed = new Set([
    'auth_session_changed',
    'captcha_cancelled',
    'captcha_challenge_failed',
    'captcha_init_failed',
    'captcha_init_network_error',
    'captcha_invalid_response',
    'captcha_state_mismatch',
  ])
  if (error && allowed.has(error.code)) return error
  return captchaError('captcha_challenge_failed')
}

class CaptchaCoordinator {
  constructor(options = {}) {
    this._BrowserWindow = options.BrowserWindow || null
    this._parentWindow = options.parentWindow || null
    this._challengeRunner = options.challengeRunner || null
    this._queue = []
    this._joined = new Map()
    this._current = null
  }

  request({ key, init }) {
    if (!key || typeof init !== 'function') {
      return Promise.reject(captchaError('captcha_invalid_response'))
    }
    const joined = this._joined.get(key)
    if (joined) return joined.promise

    let resolve
    let reject
    const promise = new Promise((accept, decline) => {
      resolve = accept
      reject = decline
    })
    const task = {
      key,
      init,
      promise,
      resolve,
      reject,
      controller: new AbortController(),
      settled: false,
    }
    this._joined.set(key, task)
    this._queue.push(task)
    this._pump()
    return promise
  }

  reset() {
    const error = captchaError('auth_session_changed')
    const tasks = [...this._queue]
    if (this._current) tasks.unshift(this._current)
    this._queue = []
    this._current = null
    for (const task of new Set(tasks)) {
      task.controller.abort()
      this._settle(task, false, error)
    }
  }

  _pump() {
    if (this._current) return
    const task = this._queue.shift()
    if (!task) return
    if (task.settled) {
      this._pump()
      return
    }
    this._current = task
    this._execute(task)
  }

  async _execute(task) {
    try {
      let result = await task.init(task.controller.signal)
      if (task.settled) return
      if (!result || (!result.captchaToken && !result.url)) {
        throw captchaError('captcha_invalid_response')
      }
      if (result.captchaToken &&
          (!Number.isSafeInteger(Number(result.expiresIn)) || Number(result.expiresIn) <= 0)) {
        throw captchaError('captcha_invalid_response')
      }
      if (result.url) result = await this._runChallenge(result.url, task.controller.signal)
      if (task.settled) return
      this._settle(task, true, result)
    } catch (error) {
      if (!task.settled) this._settle(task, false, normalizeCaptchaError(error))
    } finally {
      if (this._current === task) {
        this._current = null
        this._pump()
      }
    }
  }

  async _runChallenge(challengeUrl, signal) {
    const state = crypto.randomBytes(16).toString('hex')
    const url = appendChallengeParams(challengeUrl, state)
    const callbackUrl = this._challengeRunner
      ? await this._challengeRunner(url, { state, signal })
      : await this._openChallengeWindow(url, signal)
    return parseCaptchaCallback(callbackUrl, state)
  }

  _openChallengeWindow(url, signal) {
    if (!this._BrowserWindow) return Promise.reject(captchaError('captcha_challenge_failed'))
    return new Promise((resolve, reject) => {
      let settled = false
      const state = new URL(url).searchParams.get('state') || ''
      const parent = typeof this._parentWindow === 'function' ? this._parentWindow() : this._parentWindow
      const win = new this._BrowserWindow({
        width: 520,
        height: 740,
        minWidth: 420,
        minHeight: 560,
        title: 'PikPak Verification',
        parent: parent || undefined,
        modal: !!parent,
        backgroundColor: '#ffffff',
        webPreferences: {
          contextIsolation: true,
          nodeIntegration: false,
          sandbox: true,
          partition: `pikpak-captcha-${state}`,
        },
      })
      const session = win.webContents.session
      const finish = (error, callbackUrl) => {
        if (settled) return
        settled = true
        signal.removeEventListener('abort', onAbort)
        if (session && typeof session.off === 'function') session.off('will-download', onDownload)
        if (!win.isDestroyed()) win.close()
        if (error) reject(error)
        else resolve(callbackUrl)
      }
      const onAbort = () => finish(captchaError('auth_session_changed'))
      const onDownload = (event) => {
        if (event && typeof event.preventDefault === 'function') event.preventDefault()
      }
      const inspectNavigation = (event, targetUrl) => {
        let protocol = ''
        try { protocol = new URL(targetUrl).protocol } catch { /* invalid below */ }
        if (protocol === 'https:') return false
        if (event && typeof event.preventDefault === 'function') event.preventDefault()
        if (protocol === 'pikpak:') finish(null, targetUrl)
        else finish(captchaError('captcha_invalid_response'))
        return true
      }

      signal.addEventListener('abort', onAbort, { once: true })
      if (session && typeof session.on === 'function') session.on('will-download', onDownload)
      win.webContents.on('will-redirect', inspectNavigation)
      win.webContents.on('will-navigate', inspectNavigation)
      win.webContents.on('did-navigate', (_event, targetUrl) => inspectNavigation(null, targetUrl))
      win.webContents.setWindowOpenHandler(() => ({ action: 'deny' }))
      win.on('closed', () => {
        if (!settled) finish(captchaError('captcha_cancelled'))
      })
      if (signal.aborted) {
        onAbort()
        return
      }
      win.loadURL(url).catch(() => finish(captchaError('captcha_challenge_failed')))
    })
  }

  _settle(task, ok, value) {
    if (task.settled) return
    task.settled = true
    if (this._joined.get(task.key) === task) this._joined.delete(task.key)
    if (ok) task.resolve(value)
    else task.reject(value)
  }
}

module.exports = {
  CAPTCHA_CALLBACK,
  CaptchaCoordinator,
  appendChallengeParams,
  constantTimeEqual,
  isCaptchaCallback,
  parseCaptchaCallback,
}
