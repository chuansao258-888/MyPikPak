'use strict'

const { EventEmitter } = require('node:events')
const ec = require('./endpoint-config')
const { sign } = require('./captcha-signer')
const {
  oAuthClientId,
  clientVersion,
  packageName,
  shieldCaptchaTimestamp,
} = require('./secrets')

const SKEW_SECONDS = 60

function now() {
  return Math.floor(Date.now() / 1000)
}

function apiDeviceId(storedDeviceId) {
  const value = String(storedDeviceId || '')
  const dot = value.indexOf('.')
  const suffix = dot >= 0 ? value.slice(dot + 1) : value
  return suffix.slice(0, 32)
}

function userIdFromAccessToken(accessToken) {
  const parts = String(accessToken || '').split('.')
  if (parts.length < 2) return ''
  try {
    const json = Buffer.from(parts[1], 'base64url').toString('utf8')
    return JSON.parse(json).sub || ''
  } catch {
    return ''
  }
}

function buildRefreshRequest(refreshToken) {
  return {
    url: `https://${ec.userHost()}/v1/auth/token`,
    headers: { 'Content-Type': 'application/json' },
    method: 'POST',
    body: JSON.stringify({
      client_id: oAuthClientId,
      grant_type: 'refresh_token',
      refresh_token: refreshToken,
    }),
  }
}

function buildCaptchaInitRequest(req) {
  const normalizedDeviceId = apiDeviceId(req.deviceId)
  const captchaSign = sign(
    oAuthClientId,
    clientVersion,
    packageName,
    normalizedDeviceId,
    shieldCaptchaTimestamp
  )
  return {
    url: `https://${ec.userHost()}/v1/shield/captcha/init`,
    headers: { 'Content-Type': 'application/json' },
    method: 'POST',
    body: JSON.stringify({
      client_id: oAuthClientId,
      action: req.action,
      device_id: normalizedDeviceId,
      captcha_token: req.previousCaptchaToken,
      meta: {
        ...captchaAccountMeta(req.meta),
        captcha_sign: captchaSign,
        client_version: clientVersion,
        package_name: packageName,
        user_id: req.userId,
        timestamp: shieldCaptchaTimestamp,
      },
    }),
  }
}

function captchaAccountMeta(meta) {
  if (!meta || typeof meta !== 'object') return {}
  for (const key of ['phone_number', 'email', 'username']) {
    if (typeof meta[key] === 'string' && meta[key]) return { [key]: meta[key] }
  }
  return {}
}

function authError(message, code) {
  const error = new Error(message)
  error.code = code
  return error
}

function safeApiReason(doc, fallback) {
  const value = doc && (doc.error_description || doc.error || doc.error_code)
  return String(value || fallback)
    .replace(/https?:\/\/[^\s"']+/gi, '[redacted-url]')
    .replace(/\b(access_token|refresh_token|captcha_token|provider_token|device_code|password)\b\s*[:=]\s*[^\s,;}]+/gi, '$1=[redacted]')
    .replace(/\b(access[ _-]?token|refresh[ _-]?token|captcha[ _-]?token|provider[ _-]?token|device[ _-]?code|password)\b\s+[^\s,;}]{8,}/gi, '$1 [redacted]')
    .replace(/[\r\n\t]+/g, ' ')
    .slice(0, 200)
}

class AuthManager {
  constructor(store, options = {}) {
    this._store = store || null
    this._tokens = (store && store.load()) || null
    this._deviceId = ''
    this._captchaToken = ''
    this._captchaExpiresAt = 0
    this._fetch = options.fetch || null
    this._authEpoch = 0
    this._refreshInFlight = null
    this._events = new EventEmitter()
  }

  _http(url, options) {
    const fetchImpl = this._fetch || globalThis.fetch
    if (typeof fetchImpl !== 'function') throw authError('network transport unavailable', 'network_unavailable')
    return fetchImpl(url, options)
  }

  get tokens() { return this._tokens }
  get accessToken() { return this._tokens && this._tokens.access || '' }
  get authEpoch() { return this._authEpoch }
  get deviceId() { return this._deviceId }
  setDeviceId(id) { this._deviceId = String(id || '') }

  setTokens(tokens) {
    const next = tokens || null
    if (next) this._persistTokens(next, 'token_persist_failed')
    this._replaceSession(next)
  }

  _replaceSession(tokens) {
    if (this._refreshInFlight) this._refreshInFlight.controller.abort()
    this._tokens = tokens
    this._captchaToken = ''
    this._captchaExpiresAt = 0
    this._authEpoch += 1
    this._events.emit('sessionChanged', this._authEpoch)
  }

  onSessionChanged(listener) {
    this._events.on('sessionChanged', listener)
    return () => this._events.off('sessionChanged', listener)
  }

  logout() {
    if (this._store && typeof this._store.clear === 'function') {
      try {
        this._store.clear()
      } catch {
        throw authError('logout persistence failed', 'logout_persist_failed')
      }
    }
    this._replaceSession(null)
  }

  _persistTokens(tokens, code) {
    if (!this._store || typeof this._store.save !== 'function') return
    try {
      this._store.save(tokens)
    } catch {
      throw authError('token persistence failed', code)
    }
  }

  get captchaToken() {
    if (this._captchaToken && this._captchaExpiresAt > 0 && now() >= this._captchaExpiresAt) {
      this._captchaToken = ''
      this._captchaExpiresAt = 0
    }
    return this._captchaToken
  }

  setCaptchaToken(token, expiresIn = 0, expectedEpoch = this._authEpoch) {
    if (expectedEpoch !== this._authEpoch) return false
    this._captchaToken = String(token || '')
    const seconds = Number(expiresIn)
    this._captchaExpiresAt = this._captchaToken && Number.isFinite(seconds) && seconds > 0
      ? now() + seconds
      : 0
    return true
  }

  hasValidAccessToken() {
    return !!this.accessToken && !this.isAccessExpired()
  }

  isAccessExpired() {
    if (!this.accessToken) return true
    return now() >= Number(this._tokens.accessExpiresAt || 0) - SKEW_SECONDS
  }

  isRefreshExpired() {
    if (!this._tokens || !this._tokens.refresh) return true
    const expiresAt = Number(this._tokens.refreshExpiresAt || 0)
    // Provider token responses (notably Google) can omit an expiry for a
    // refresh token. Zero means "unknown/not supplied", not "expired now".
    return expiresAt > 0 && now() >= expiresAt
  }

  buildHeaders(headers, options = {}) {
    const settings = {
      authorization: options.authorization !== false,
      captcha: options.captcha !== false,
      device: options.device !== false,
    }
    const out = { ...headers }
    if (settings.authorization && this.accessToken) out.Authorization = `Bearer ${this.accessToken}`
    if (settings.device && this._deviceId) out['X-Device-ID'] = apiDeviceId(this._deviceId)
    if (settings.captcha && this.captchaToken) out['x-captcha-token'] = this.captchaToken
    return out
  }

  applyAuth(headers) {
    return this.buildHeaders(headers)
  }

  refresh() {
    const epoch = this._authEpoch
    if (this._refreshInFlight && this._refreshInFlight.epoch === epoch) {
      return this._refreshInFlight.promise
    }
    if (this.isRefreshExpired()) return Promise.reject(authError('refresh token expired', 'refresh_expired'))
    const controller = new AbortController()
    const entry = { epoch, controller, promise: null }
    entry.promise = this._performRefresh(epoch, controller.signal)
      .finally(() => {
        if (this._refreshInFlight === entry) this._refreshInFlight = null
      })
    this._refreshInFlight = entry
    return entry.promise
  }

  async _performRefresh(epoch, signal) {
    const refreshToken = this._tokens.refresh
    const previousRefreshExpiry = this._tokens.refreshExpiresAt
    const req = buildRefreshRequest(refreshToken)
    const headers = this.buildHeaders(req.headers, { authorization: false, captcha: false })
    let response
    try {
      response = await this._http(req.url, { method: req.method, headers, body: req.body, signal })
    } catch (error) {
      if (epoch !== this._authEpoch || signal.aborted) throw authError('auth session changed', 'auth_session_changed')
      throw authError('token refresh network failed', 'refresh_network_error')
    }
    let raw
    try {
      raw = await response.text()
    } catch {
      if (epoch !== this._authEpoch || signal.aborted) throw authError('auth session changed', 'auth_session_changed')
      throw authError('token refresh response read failed', 'refresh_network_error')
    }
    const doc = parseJson(raw)
    if (epoch !== this._authEpoch) throw authError('auth session changed', 'auth_session_changed')
    if (!doc) throw authError(`HTTP ${response.status}: refresh malformed response`, 'refresh_malformed_response')
    if (!response.ok) {
      throw authError(`HTTP ${response.status}: refresh failed: ${safeApiReason(doc, `HTTP ${response.status}`)}`, 'refresh_failed')
    }
    if (!doc.access_token) throw authError('refresh failed: missing access_token', 'refresh_missing_token')
    const nowSecs = now()
    const expiresIn = Number(doc.expires_in) || 3600
    const refreshExpiresIn = Number(doc.refresh_token_expires_in) || 0
    const tokens = {
      access: doc.access_token,
      refresh: doc.refresh_token || refreshToken,
      accessExpiresAt: nowSecs + expiresIn,
      refreshExpiresAt: refreshExpiresIn > 0 ? nowSecs + refreshExpiresIn : previousRefreshExpiry,
    }
    if (epoch !== this._authEpoch) throw authError('auth session changed', 'auth_session_changed')
    this._persistTokens(tokens, 'refresh_persist_failed')
    if (epoch !== this._authEpoch) throw authError('auth session changed', 'auth_session_changed')
    this._tokens = tokens
    return tokens
  }

  async initCaptcha(action, options = {}) {
    if (!action) throw authError('captcha action is empty', 'captcha_action_empty')
    if (!this._deviceId) throw authError('device id is empty', 'captcha_device_missing')
    const expectedEpoch = options.expectedEpoch === undefined ? this._authEpoch : options.expectedEpoch
    if (expectedEpoch !== this._authEpoch) throw authError('auth session changed', 'auth_session_changed')
    const req = buildCaptchaInitRequest({
      action,
      deviceId: this._deviceId,
      userId: options.userId === undefined ? userIdFromAccessToken(this.accessToken) : options.userId,
      previousCaptchaToken: this.captchaToken,
      meta: options.meta,
    })
    const headers = this.buildHeaders(req.headers, { authorization: options.authenticated !== false })
    let response
    try {
      response = await this._http(req.url, { method: req.method, headers, body: req.body, signal: options.signal })
    } catch (error) {
      if (expectedEpoch !== this._authEpoch || options.signal && options.signal.aborted) {
        throw authError('auth session changed', 'auth_session_changed')
      }
      throw authError('captcha init network failed', 'captcha_init_network_error')
    }
    let raw
    try {
      raw = await response.text()
    } catch {
      if (expectedEpoch !== this._authEpoch || options.signal && options.signal.aborted) {
        throw authError('auth session changed', 'auth_session_changed')
      }
      throw authError('captcha init response read failed', 'captcha_init_network_error')
    }
    const doc = parseJson(raw)
    if (expectedEpoch !== this._authEpoch) throw authError('auth session changed', 'auth_session_changed')
    if (!doc) throw authError(`HTTP ${response.status}: captcha init malformed response`, 'captcha_invalid_response')
    if (!response.ok) {
      throw authError(`HTTP ${response.status}: captcha init failed: ${safeApiReason(doc, `HTTP ${response.status}`)}`, 'captcha_init_failed')
    }
    const expiresIn = Number(doc.expires_in)
    if (doc.captcha_token) {
      if (!Number.isSafeInteger(expiresIn) || expiresIn <= 0) {
        throw authError('captcha init response had invalid expiry', 'captcha_invalid_response')
      }
      this.setCaptchaToken(doc.captcha_token, expiresIn, expectedEpoch)
      return { captchaToken: doc.captcha_token, expiresIn }
    }
    if (typeof doc.url === 'string' && doc.url) {
      return { url: doc.url }
    }
    throw authError('captcha init response had no token or challenge', 'captcha_invalid_response')
  }

  async requestCaptchaToken(action) {
    const result = await this.initCaptcha(action)
    if (result.captchaToken) return result.captchaToken
    throw authError('interactive captcha required', 'captcha_interaction_required')
  }
}

function parseJson(raw) {
  try {
    return JSON.parse(raw)
  } catch {
    return null
  }
}

module.exports = {
  AuthManager,
  apiDeviceId,
  userIdFromAccessToken,
  buildRefreshRequest,
  buildCaptchaInitRequest,
  now,
  SKEW_SECONDS,
}
