'use strict'

const { HostFailover } = require('./host-failover')
const { looksLikeCaptchaError, jsonErrorReason } = require('./pikpak-helpers')
const { apiDeviceId, userIdFromAccessToken } = require('./auth-manager')

class ApiError extends Error {
  constructor(message, code, status = 0) {
    super(message)
    this.name = 'ApiError'
    this.code = code
    this.status = status
  }
}

function sanitizeErrorReason(value, fallback = 'request failed') {
  let reason = String(value || fallback)
  reason = reason
    .replace(/https?:\/\/[^\s"']+/gi, '[redacted-url]')
    .replace(/\b(Bearer)\s+[^\s"']+/gi, '$1 [redacted]')
    .replace(/\b(access_token|refresh_token|captcha_token|provider_token|device_code|client_secret|password)\b\s*[:=]\s*[^\s,;}]+/gi, '$1=[redacted]')
    .replace(/[?&](access_token|refresh_token|captcha_token|provider_token|device_code|code|password)=[^&#\s]*/gi, '$1=[redacted]')
    .replace(/\b[A-Za-z]:\\[^\r\n"']*/g, '[redacted-path]')
    .replace(/\\\\[^\\\s]+\\[^\r\n"']*/g, '[redacted-path]')
    .replace(/[\r\n\t]+/g, ' ')
    .trim()
  return (reason || fallback).slice(0, 240)
}

function responseError(operation, status, doc) {
  const reason = sanitizeErrorReason(jsonErrorReason(doc), `HTTP ${status}`)
  return new ApiError(`HTTP ${status}: ${operation} failed: ${reason}`, `api_http_${status}`, status)
}

function failoverUrls(url, method) {
  if (method !== 'GET' && method !== 'HEAD') return [url]
  try {
    const parsed = new URL(url)
    const policy = new HostFailover(parsed.host)
    const suffix = `${parsed.pathname}${parsed.search}`
    const urls = []
    while (!policy.exhausted()) {
      const candidate = policy.nextUrl(suffix)
      if (candidate) urls.push(candidate)
    }
    return urls.length ? urls : [url]
  } catch {
    return [url]
  }
}

class PikPakApiTransport {
  constructor(auth, options = {}) {
    this._auth = auth
    this._fetch = options.fetch || null
    this._captchaCoordinator = options.captchaCoordinator || null
  }

  _http(url, options) {
    const fetchImpl = this._fetch || globalThis.fetch
    if (typeof fetchImpl !== 'function') throw new ApiError('network transport unavailable', 'network_unavailable')
    return fetchImpl(url, options)
  }

  async request(descriptor) {
    const method = String(descriptor.method || 'GET').toUpperCase()
    const operation = descriptor.operation || 'request'
    const authenticated = descriptor.authenticated !== false
    if (authenticated) await this._ensureAuthenticated()

    const urls = failoverUrls(descriptor.url, method)
    let unauthorizedBudget = 1
    let captchaBudget = descriptor.captchaAction ? 1 : 0
    let lastError = null

    for (const url of urls) {
      while (true) {
        const usedToken = this._auth && this._auth.accessToken || ''
        const headers = this._auth
          ? this._auth.buildHeaders(descriptor.headers || {}, {
              authorization: authenticated,
              captcha: !!descriptor.captchaAction,
            })
          : { ...(descriptor.headers || {}) }
        let response
        try {
          response = await this._http(url, {
            method,
            headers,
            body: descriptor.body,
            signal: descriptor.signal,
          })
        } catch (error) {
          lastError = new ApiError(`${operation} network failed`, 'api_network_error')
          if (method === 'GET' || method === 'HEAD') break
          throw lastError
        }

        let raw
        try {
          raw = await response.text()
        } catch {
          lastError = new ApiError(`${operation} response read failed`, 'api_network_error')
          if (method === 'GET' || method === 'HEAD') break
          throw lastError
        }
        const doc = parseJson(raw)
        if (response.status === 401 && authenticated) {
          if (unauthorizedBudget <= 0) throw responseError(operation, response.status, doc)
          unauthorizedBudget -= 1
          const currentToken = this._auth.accessToken
          if (!currentToken || currentToken === usedToken) await this._auth.refresh()
          continue
        }
        if (!response.ok && captchaBudget > 0 && looksLikeCaptchaError(doc, raw)) {
          captchaBudget -= 1
          this._auth.setCaptchaToken('')
          await this._acquireCaptcha(descriptor)
          continue
        }
        if (!response.ok && response.status >= 500 && (method === 'GET' || method === 'HEAD')) {
          lastError = responseError(operation, response.status, doc)
          break
        }
        if (!response.ok && Array.isArray(descriptor.passthroughStatuses) &&
            descriptor.passthroughStatuses.includes(response.status)) {
          return descriptor.returnResponse ? { raw, status: response.status, ok: false } : raw
        }
        if (!response.ok) throw responseError(operation, response.status, doc)
        return descriptor.returnResponse ? { raw, status: response.status, ok: true } : raw
      }
    }
    throw lastError || new ApiError(`${operation} failed`, 'api_request_failed')
  }

  async _ensureAuthenticated() {
    if (!this._auth) throw new ApiError('auth manager not wired', 'auth_unavailable')
    if (this._auth.hasValidAccessToken()) return
    if (this._auth.isRefreshExpired()) throw new ApiError('not signed in', 'not_signed_in')
    await this._auth.refresh()
  }

  async _acquireCaptcha(descriptor) {
    const epoch = this._auth.authEpoch
    const action = descriptor.captchaAction
    const accountId = descriptor.accountId || userIdFromAccessToken(this._auth.accessToken || '')
    const key = JSON.stringify([
      epoch,
      accountId,
      apiDeviceId(this._auth.deviceId || ''),
      action,
    ])
    const init = (signal) => this._auth.initCaptcha(action, {
      signal,
      expectedEpoch: epoch,
      authenticated: descriptor.authenticated !== false,
      userId: descriptor.captchaUserId,
      meta: descriptor.captchaMeta,
    })
    let result
    if (this._captchaCoordinator && typeof this._captchaCoordinator.request === 'function') {
      result = await this._captchaCoordinator.request({ key, init })
    } else {
      result = await init(descriptor.signal)
      if (result.url) {
        throw new ApiError('interactive captcha unavailable', 'captcha_interaction_unavailable')
      }
    }
    if (this._auth.authEpoch !== epoch) throw new ApiError('auth session changed', 'auth_session_changed')
    if (result && result.captchaToken) {
      this._auth.setCaptchaToken(result.captchaToken, result.expiresIn, epoch)
    }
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
  ApiError,
  PikPakApiTransport,
  failoverUrls,
  sanitizeErrorReason,
}
