'use strict'

// Port of src/api/AuthManager.cpp. Owns the active token set, refreshes it
// against /v1/auth/token, and requests captcha tokens from
// /v1/shield/captcha/init. The captcha_sign uses the migrated signer, so a
// wrong sign here would break every shielded (list/trash) request.

const ec = require('./endpoint-config')
const { sign } = require('./captcha-signer')
const {
  oAuthClientId,
  clientVersion,
  packageName,
  shieldCaptchaTimestamp,
} = require('./secrets')

// 60s skew margin, matching the C++ client.
const SKEW_SECONDS = 60

function now() {
  return Math.floor(Date.now() / 1000)
}

// The API device id is the part after the first '.', truncated to 32 chars.
// "wdi10.<32 hex>" -> the 32 hex portion.
function apiDeviceId(storedDeviceId) {
  const dot = storedDeviceId.indexOf('.')
  const suffix = dot >= 0 ? storedDeviceId.slice(dot + 1) : storedDeviceId
  return suffix.slice(0, 32)
}

// Decode the JWT payload's `sub` (user id) from the access token. Empty on
// any malformed token.
function userIdFromAccessToken(accessToken) {
  const parts = accessToken.split('.')
  if (parts.length < 2) return ''
  try {
    const json = Buffer.from(parts[1], 'base64url').toString('utf8')
    return JSON.parse(json).sub || ''
  } catch {
    return ''
  }
}

function buildRefreshRequest(refreshToken) {
  const body = JSON.stringify({
    client_id: oAuthClientId,
    grant_type: 'refresh_token',
    refresh_token: refreshToken,
  })
  return {
    url: `https://${ec.userHost()}/v1/auth/token`,
    headers: { 'Content-Type': 'application/json' },
    method: 'POST',
    body,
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
  const meta = {
    captcha_sign: captchaSign,
    client_version: clientVersion,
    package_name: packageName,
    user_id: req.userId,
    timestamp: shieldCaptchaTimestamp,
  }
  const body = JSON.stringify({
    client_id: oAuthClientId,
    action: req.action,
    device_id: normalizedDeviceId,
    captcha_token: req.previousCaptchaToken,
    meta,
  })
  return {
    url: `https://${ec.userHost()}/v1/shield/captcha/init`,
    headers: { 'Content-Type': 'application/json' },
    method: 'POST',
    body,
  }
}

class AuthManager {
  // store: optional { load(), save(set) } (Phase 3 wires real persistence).
  // options.fetch: HTTP transport — defaults to globalThis.fetch. The app wires
  // Electron's net.fetch (honors system proxy); plain Node fetch would bypass it.
  constructor(store, options = {}) {
    this._store = store || null
    this._tokens = (store && store.load()) || null
    this._deviceId = ''
    this._captchaToken = ''
    this._fetch = options.fetch || null
  }

  // Resolve the HTTP transport: an injected fetch (production = Electron
  // net.fetch, honors system proxy) wins; otherwise globalThis.fetch is read
  // at call time so tests that stub global.fetch after construction still work.
  _http(url, opts) {
    return (this._fetch || globalThis.fetch)(url, opts)
  }

  get tokens() {
    return this._tokens
  }
  setTokens(t) {
    this._tokens = t
  }
  get deviceId() {
    return this._deviceId
  }
  setDeviceId(id) {
    this._deviceId = id
  }
  get captchaToken() {
    return this._captchaToken
  }
  setCaptchaToken(token) {
    this._captchaToken = token
  }

  hasValidAccessToken() {
    return !!this._tokens && !!this._tokens.access && !this.isAccessExpired()
  }
  isAccessExpired() {
    if (!this._tokens || !this._tokens.access) return true
    return now() >= this._tokens.accessExpiresAt - SKEW_SECONDS
  }
  isRefreshExpired() {
    if (!this._tokens || !this._tokens.refresh) return true
    return now() >= this._tokens.refreshExpiresAt
  }

  // Merge Authorization + X-Device-ID + x-captcha-token into outgoing headers.
  applyAuth(headers) {
    const out = { ...headers }
    if (this._tokens && this._tokens.access) {
      out.Authorization = `Bearer ${this._tokens.access}`
    }
    if (this._deviceId) out['X-Device-ID'] = apiDeviceId(this._deviceId)
    if (this._captchaToken) out['x-captcha-token'] = this._captchaToken
    return out
  }

  async refresh() {
    if (this.isRefreshExpired()) throw new Error('refresh token expired')
    const req = buildRefreshRequest(this._tokens.refresh)
    const authedHeaders = this._deviceId
      ? { ...req.headers, 'X-Device-ID': apiDeviceId(this._deviceId) }
      : req.headers
    const res = await this._http(req.url, { method: 'POST', headers: authedHeaders, body: req.body })
    const raw = await res.text()
    let doc = null
    try {
      doc = JSON.parse(raw)
    } catch {
      throw new Error(`HTTP ${res.status}: refresh malformed response (not JSON)`)
    }
    if (!res.ok) {
      const reason = doc.error_description || doc.error || `HTTP ${res.status}`
      throw new Error(`HTTP ${res.status}: refresh failed: ${reason}`)
    }
    const access = doc.access_token
    if (!access) throw new Error('refresh failed: missing access_token')
    const nowSecs = now()
    const expiresIn = Number(doc.expires_in) || 0
    const refreshExpiresIn = Number(doc.refresh_token_expires_in) || 0
    const set = {
      access,
      refresh: doc.refresh_token || this._tokens.refresh,
      accessExpiresAt: nowSecs + (expiresIn > 0 ? expiresIn : 3600),
      refreshExpiresAt: refreshExpiresIn > 0 ? nowSecs + refreshExpiresIn : this._tokens.refreshExpiresAt,
    }
    this._tokens = set
    if (this._store) this._store.save(set)
    return set
  }

  async requestCaptchaToken(action) {
    if (!action) throw new Error('captcha action is empty')
    if (!this._deviceId) throw new Error('device id is empty')
    const initReq = {
      action,
      deviceId: this._deviceId,
      userId: userIdFromAccessToken(this._tokens && this._tokens.access ? this._tokens.access : ''),
      previousCaptchaToken: this._captchaToken,
    }
    const req = buildCaptchaInitRequest(initReq)
    const headers = this.applyAuth(req.headers)
    const res = await this._http(req.url, { method: 'POST', headers, body: req.body })
    const raw = await res.text()
    let doc = null
    try {
      doc = JSON.parse(raw)
    } catch {
      throw new Error(`HTTP ${res.status}: captcha init malformed response (not JSON)`)
    }
    if (!res.ok) {
      const reason = doc.error_description || doc.error || `HTTP ${res.status}`
      throw new Error(`HTTP ${res.status}: captcha init failed: ${reason}`)
    }
    const token = doc.captcha_token
    if (!token) {
      if (doc.url) throw new Error('interactive captcha required')
      throw new Error('captcha init response had no token')
    }
    this._captchaToken = token
    return token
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
