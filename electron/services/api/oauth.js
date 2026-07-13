'use strict'

// Pure request-shape and callback-validation helpers for PikPak authentication.
// Provider identifiers stay behind a fixed method-key allowlist so the Renderer
// cannot select an arbitrary backend provider.

const { randomBytes, createHash } = require('node:crypto')
const ec = require('./endpoint-config')
const { oAuthClientId, oAuthRedirectUri, verifierAlphabet } = require('./secrets')

const PROVIDER_PROFILES = Object.freeze({
  google: Object.freeze({
    method: 'google', label: 'Google', providerType: 'google', providerId: 'google.com',
  }),
  facebook: Object.freeze({
    method: 'facebook', label: 'Facebook', providerType: 'facebook', providerId: 'facebook.v2.com',
  }),
  apple: Object.freeze({
    method: 'apple', label: 'Apple', providerType: 'apple', providerId: 'apple.com',
  }),
})

function providerProfile(methodKey) {
  return typeof methodKey === 'string' && Object.hasOwn(PROVIDER_PROFILES, methodKey)
    ? PROVIDER_PROFILES[methodKey]
    : null
}

function buildLoginRequest(user, pass) {
  return {
    url: `https://${ec.userHost()}/v1/auth/signin`,
    headers: { 'Content-Type': 'application/json' },
    method: 'POST',
    body: JSON.stringify({
      client_id: oAuthClientId,
      username: user,
      password: pass,
    }),
  }
}

function captchaMetaForAccount(account) {
  if (account.startsWith('+')) return { phone_number: account }
  if (account.includes('@')) return { email: account }
  return { username: account }
}

// Random URL-safe code_verifier, clamped to RFC 7636 bounds (43..128).
function generateCodeVerifier(length = 43) {
  if (length < 43) length = 43
  if (length > 128) length = 128
  let out = ''
  const n = verifierAlphabet.length
  const buf = randomBytes(length)
  for (let i = 0; i < length; i++) out += verifierAlphabet[buf[i] % n]
  return out
}

function codeChallengeS256(verifier) {
  return createHash('sha256').update(verifier, 'utf8').digest('base64url')
}

function generateState() {
  return randomBytes(16).toString('hex')
}

function buildProviderStatePayload(state, redirectUri) {
  return encodeURIComponent(JSON.stringify({ state, redirect_uri: redirectUri }))
}

function parseProviderStatePayload(value) {
  if (typeof value !== 'string' || !value) return null
  try {
    const parsed = JSON.parse(decodeURIComponent(value))
    if (!parsed || typeof parsed.state !== 'string' || !parsed.state) return null
    if (typeof parsed.redirect_uri !== 'string' || !parsed.redirect_uri) return null
    return { state: parsed.state, redirectUri: parsed.redirect_uri }
  } catch {
    return null
  }
}

function callbackTarget(url) {
  return `${url.protocol}//${url.host}${url.pathname}`
}

function parseProviderCallback(callbackUrl, options = {}) {
  const profile = options.profile
  const redirectUri = options.redirectUri
  const expectedState = parseProviderStatePayload(options.statePayload)
  let callback
  let expectedCallback
  try {
    callback = new URL(callbackUrl)
    expectedCallback = new URL(redirectUri)
  } catch {
    return { ok: false, code: 'oauth_invalid_callback', reason: 'provider login callback mismatch' }
  }
  if (!profile || callbackTarget(callback) !== callbackTarget(expectedCallback)) {
    return { ok: false, code: 'oauth_invalid_callback', reason: 'provider login callback mismatch' }
  }

  const actualState = parseProviderStatePayload(callback.searchParams.get('state') || '')
  if (!expectedState || !actualState || actualState.state !== expectedState.state ||
      actualState.redirectUri !== expectedState.redirectUri || actualState.redirectUri !== redirectUri) {
    return { ok: false, code: 'oauth_state_mismatch', reason: 'provider login state mismatch' }
  }

  const providerError = callback.searchParams.get('error') || ''
  if (providerError) {
    const facebookDenied = profile.method === 'facebook' &&
      providerError === 'access_denied' && callback.searchParams.get('error_reason') === 'user_denied'
    if (facebookDenied || profile.method === 'apple') {
      return { ok: false, code: 'oauth_cancelled', reason: 'provider login cancelled' }
    }
    return { ok: false, code: 'oauth_provider_error', reason: 'provider login failed' }
  }

  const providerCode = callback.searchParams.get('code') || ''
  if (!providerCode) {
    return profile.method === 'apple'
      ? { ok: false, code: 'oauth_cancelled', reason: 'provider login cancelled' }
      : { ok: false, code: 'oauth_invalid_response', reason: 'provider login response missing code' }
  }
  if (profile.method === 'apple') {
    const providerIdToken = callback.searchParams.get('id_token') || ''
    if (!providerIdToken) {
      return { ok: false, code: 'oauth_invalid_response', reason: 'provider login response missing id token' }
    }
    return { ok: true, providerCode: '', providerIdToken }
  }
  return { ok: true, providerCode, providerIdToken: '' }
}

function buildProviderUriRequest(req) {
  const url = new URL(`https://${ec.userHost()}/v1/auth/provider/uri`)
  url.searchParams.set('client_id', oAuthClientId)
  url.searchParams.set('provider_id', req.providerId)
  url.searchParams.set('redirect_uri', req.redirectUri)
  url.searchParams.set('state', req.state)
  if (req.codeChallenge) url.searchParams.set('other_params[code_challenge]', req.codeChallenge)
  if (req.codeChallengeMethod) {
    url.searchParams.set('other_params[code_challenge_method]', req.codeChallengeMethod)
  }
  return {
    url: url.toString(),
    headers: { 'Content-Type': 'application/x-www-form-urlencoded' },
    method: 'GET',
  }
}

function buildProviderTokenRequest(req) {
  const body = {
    client_id: oAuthClientId,
    provider_id: req.providerId,
    provider_redirect_uri: req.redirectUri,
  }
  if (req.providerIdToken) body.provider_id_token = req.providerIdToken
  else body.provider_code = req.providerCode
  return {
    url: `https://${ec.userHost()}/v1/auth/provider/token`,
    headers: { 'Content-Type': 'application/json' },
    method: 'POST',
    body: JSON.stringify(body),
  }
}

function buildSignInWithProviderRequest(providerToken) {
  return {
    url: `https://${ec.userHost()}/v1/auth/signin/with/provider`,
    headers: { 'Content-Type': 'application/json' },
    method: 'POST',
    body: JSON.stringify({ client_id: oAuthClientId, provider_token: providerToken }),
  }
}

function buildDeviceCodeRequest() {
  return {
    url: `https://${ec.userHost()}/v1/auth/device/code`,
    headers: { 'Content-Type': 'application/json' },
    method: 'POST',
    body: JSON.stringify({ client_id: oAuthClientId }),
  }
}

function buildDeviceTokenRequest(deviceCode) {
  return {
    url: `https://${ec.userHost()}/v1/auth/token`,
    headers: { 'Content-Type': 'application/json' },
    method: 'POST',
    body: JSON.stringify({
      client_id: oAuthClientId,
      grant_type: 'urn:ietf:params:oauth:grant-type:device_code',
      device_code: deviceCode,
    }),
  }
}

module.exports = {
  providerProfile,
  buildLoginRequest,
  captchaMetaForAccount,
  generateCodeVerifier,
  codeChallengeS256,
  generateState,
  buildProviderStatePayload,
  parseProviderStatePayload,
  parseProviderCallback,
  buildProviderUriRequest,
  buildProviderTokenRequest,
  buildSignInWithProviderRequest,
  buildDeviceCodeRequest,
  buildDeviceTokenRequest,
  oAuthClientId,
  oAuthRedirectUri,
}
