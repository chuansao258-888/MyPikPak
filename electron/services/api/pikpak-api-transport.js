'use strict'

const { HostFailover } = require('./host-failover')
const { looksLikeCaptchaError, jsonErrorReason } = require('./pikpak-helpers')
const { apiDeviceId, userIdFromAccessToken } = require('./auth-manager')

class ApiError extends Error {
  constructor(message, code, status = 0, options = {}) {
    super(message)
    this.name = 'ApiError'
    this.code = code
    this.status = status
    if (Number.isFinite(options.retryAfterSeconds)) {
      this.retryAfterSeconds = options.retryAfterSeconds
    }
  }
}

function sanitizeErrorReason(value, fallback = 'request failed') {
  let reason = String(value || fallback)
  reason = reason
    .replace(/https?:\/\/[^\s"']+/gi, '[redacted-url]')
    .replace(/\b(Bearer)\s+[^\s"']+/gi, '$1 [redacted]')
    .replace(/\b(access_token|refresh_token|captcha_token|provider_token|device_code|client_secret|password)\b\s*[:=]\s*[^\s,;}]+/gi, '$1=[redacted]')
    .replace(/\b(access[ _-]?token|refresh[ _-]?token|captcha[ _-]?token|provider[ _-]?token|device[ _-]?code|client[ _-]?secret|password)\b\s+[^\s,;}]{8,}/gi, '$1 [redacted]')
    .replace(/[?&](access_token|refresh_token|captcha_token|provider_token|device_code|code|password)=[^&#\s]*/gi, '$1=[redacted]')
    .replace(/\b[A-Za-z]:\\[^\r\n"']*/g, '[redacted-path]')
    .replace(/\\\\[^\\\s]+\\[^\r\n"']*/g, '[redacted-path]')
    .replace(/[\r\n\t]+/g, ' ')
    .trim()
  return (reason || fallback).slice(0, 240)
}

function retryAfterSeconds(response) {
  if (!response || !response.headers || typeof response.headers.get !== 'function') return null
  const value = String(response.headers.get('retry-after') || '').trim()
  if (!value) return null
  const seconds = Number(value)
  if (Number.isFinite(seconds)) return Math.max(0, seconds)
  const at = Date.parse(value)
  if (!Number.isFinite(at)) return null
  return Math.max(0, Math.ceil((at - Date.now()) / 1000))
}

function responseError(operation, status, doc, response = null) {
  const reason = sanitizeErrorReason(jsonErrorReason(doc), `HTTP ${status}`)
  const retryAfter = status === 429 ? retryAfterSeconds(response) : null
  return new ApiError(
    `HTTP ${status}: ${operation} failed: ${reason}`,
    `api_http_${status}`,
    status,
    Number.isFinite(retryAfter) ? { retryAfterSeconds: retryAfter } : {}
  )
}

function requestAborted(descriptor, error) {
  return !!(descriptor && descriptor.signal && descriptor.signal.aborted) ||
    !!(error && error.name === 'AbortError')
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
    if (descriptor.expectedAuthEpoch !== undefined &&
        (!this._auth || this._auth.authEpoch !== descriptor.expectedAuthEpoch)) {
      throw new ApiError('auth session changed', 'auth_session_changed')
    }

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
        if (descriptor.expectedAuthEpoch !== undefined &&
            (!this._auth || this._auth.authEpoch !== descriptor.expectedAuthEpoch)) {
          throw new ApiError('auth session changed', 'auth_session_changed')
        }
        let response
        try {
          response = await this._http(url, {
            method,
            headers,
            body: descriptor.body,
            signal: descriptor.signal,
          })
        } catch (error) {
          if (requestAborted(descriptor, error)) {
            throw new ApiError(`${operation} aborted`, 'request_aborted')
          }
          lastError = new ApiError(`${operation} network failed`, 'api_network_error')
          if (method === 'GET' || method === 'HEAD') break
          throw lastError
        }

        let raw
        try {
          raw = await response.text()
        } catch (error) {
          if (requestAborted(descriptor, error)) {
            throw new ApiError(`${operation} aborted`, 'request_aborted')
          }
          lastError = new ApiError(`${operation} response read failed`, 'api_network_error')
          if (method === 'GET' || method === 'HEAD') break
          throw lastError
        }
        if (descriptor.expectedAuthEpoch !== undefined &&
            (!this._auth || this._auth.authEpoch !== descriptor.expectedAuthEpoch)) {
          throw new ApiError('auth session changed', 'auth_session_changed')
        }
        const doc = parseJson(raw)
        if (response.status === 401 && authenticated) {
          if (unauthorizedBudget <= 0) throw responseError(operation, response.status, doc, response)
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
          lastError = responseError(operation, response.status, doc, response)
          break
        }
        if (!response.ok && Array.isArray(descriptor.passthroughStatuses) &&
            descriptor.passthroughStatuses.includes(response.status)) {
          return descriptor.returnResponse ? { raw, status: response.status, ok: false } : raw
        }
        if (!response.ok) throw responseError(operation, response.status, doc, response)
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
  retryAfterSeconds,
  sanitizeErrorReason,
}
