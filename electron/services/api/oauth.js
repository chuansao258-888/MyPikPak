'use strict'

// Port of the OAuth/PKCE helpers and provider-flow request builders in
// src/api/PikPakClient.cpp (generateCodeVerifier, codeChallengeS256,
// generateState, buildProviderUriRequest, buildProviderTokenRequest,
// extractProviderCode). Pure functions, fully unit-testable.

const { randomBytes, createHash, randomInt } = require('node:crypto')
const ec = require('./endpoint-config')
const { oAuthClientId, oAuthRedirectUri, verifierAlphabet } = require('./secrets')

function buildLoginRequest(user, pass, deviceId, timestamp) {
  const { androidClientId, androidClientSecret } = require('./secrets')
  const params = new URLSearchParams()
  params.set('client_id', androidClientId)
  params.set('client_secret', androidClientSecret)
  params.set('grant_type', 'password')
  params.set('username', user)
  params.set('password', pass)
  return {
    url: `https://${ec.userHost()}/v1/auth/token`,
    headers: { 'Content-Type': 'application/x-www-form-urlencoded', 'X-Device-ID': deviceId },
    body: params.toString(),
    // timestamp unused pre-captcha (captcha_sign attached on challenge).
  }
}

// Random URL-safe code_verifier, clamped to RFC 7636 bounds (43..128).
function generateCodeVerifier(length = 43) {
  if (length < 43) length = 43
  if (length > 128) length = 128
  let out = ''
  const n = verifierAlphabet.length
  // crypto.randomInt avoids Math.random bias across the alphabet.
  const buf = randomBytes(length)
  for (let i = 0; i < length; i++) out += verifierAlphabet[buf[i] % n]
  return out
}

// base64url_no_pad(SHA256(verifier)) — the code_challenge.
function codeChallengeS256(verifier) {
  return createHash('sha256')
    .update(verifier, 'utf8')
    .digest('base64url')
}

// 16 random bytes -> 32 lowercase hex chars (CSRF state).
function generateState() {
  return randomBytes(16).toString('hex')
}

// GET /v1/auth/provider/uri. `other_params[code_challenge]`/`[code_challenge_method]`
// are only sent when a challenge is present (Google provider omits PKCE).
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

// POST /v1/auth/provider/token (JSON). No PKCE for the Google provider.
function buildProviderTokenRequest(req) {
  const body = {
    client_id: oAuthClientId,
    provider_id: req.providerId,
    provider_redirect_uri: req.redirectUri,
    provider_code: req.providerCode,
  }
  return {
    url: `https://${ec.userHost()}/v1/auth/provider/token`,
    headers: { 'Content-Type': 'application/json' },
    method: 'POST',
    body: JSON.stringify(body),
  }
}

// POST /v1/auth/signin/with/provider. The official desktop path may return a
// provider_token from provider/token first; this second exchange returns the
// regular PikPak access/refresh token pair.
function buildSignInWithProviderRequest(providerToken) {
  return {
    url: `https://${ec.userHost()}/v1/auth/signin/with/provider`,
    headers: { 'Content-Type': 'application/json' },
    method: 'POST',
    body: JSON.stringify({
      client_id: oAuthClientId,
      provider_token: providerToken,
    }),
  }
}

function buildDeviceCodeRequest() {
  return {
    url: `https://${ec.userHost()}/v1/auth/device/code`,
    headers: { 'Content-Type': 'application/json' },
    method: 'POST',
    body: JSON.stringify({
      client_id: oAuthClientId,
    }),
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

// Extract `code` from a pasted redirect URL; empty if missing or state mismatch.
function extractProviderCode(pastedUrl, expectedState) {
  let u
  try {
    u = new URL(pastedUrl)
  } catch {
    return ''
  }
  if (expectedState !== undefined && expectedState !== '') {
    if (u.searchParams.get('state') !== expectedState) return ''
  }
  return u.searchParams.get('code') || ''
}

module.exports = {
  buildLoginRequest,
  generateCodeVerifier,
  codeChallengeS256,
  generateState,
  buildProviderUriRequest,
  buildProviderTokenRequest,
  buildSignInWithProviderRequest,
  buildDeviceCodeRequest,
  buildDeviceTokenRequest,
  extractProviderCode,
  oAuthClientId,
  oAuthRedirectUri,
  oAuthProviderId: require('./secrets').oAuthProviderId,
}
