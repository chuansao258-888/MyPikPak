const test = require('node:test')
const assert = require('node:assert')
const oauth = require('../services/api/oauth')

// Ported from tests/test_oauth.cpp and tests/test_login_request.cpp.

test('code_verifier length and alphabet', () => {
  const v = oauth.generateCodeVerifier(64)
  assert.strictEqual(v.length, 64)
  assert.match(v, /^[A-Za-z0-9-._~]+$/)
})

test('code_verifier clamps to RFC 7636 bounds', () => {
  assert.strictEqual(oauth.generateCodeVerifier(10).length, 43)
  assert.strictEqual(oauth.generateCodeVerifier(500).length, 128)
})

test('code_challenge is base64url no padding, length 43, re-derivable', () => {
  const verifier = 'test-verifier-for-pikpak-oauth-1234567890abc'
  const challenge = oauth.codeChallengeS256(verifier)
  assert.ok(!challenge.includes('='))
  assert.match(challenge, /^[A-Za-z0-9_-]+$/)
  assert.strictEqual(challenge.length, 43) // SHA256 32 bytes -> 43 base64url chars
  // Independent re-derivation
  const expected = require('node:crypto')
    .createHash('sha256')
    .update(verifier, 'utf8')
    .digest('base64url')
  assert.strictEqual(challenge, expected)
})

test('state is 32 hex chars and unique', () => {
  const s1 = oauth.generateState()
  const s2 = oauth.generateState()
  assert.strictEqual(s1.length, 32)
  assert.match(s1, /^[0-9a-f]+$/)
  assert.notStrictEqual(s1, s2)
})

test('provider profiles own the fixed method-to-provider mapping', () => {
  assert.deepStrictEqual(oauth.providerProfile('google'), {
    method: 'google', label: 'Google', providerType: 'google', providerId: 'google.com',
  })
  assert.deepStrictEqual(oauth.providerProfile('facebook'), {
    method: 'facebook', label: 'Facebook', providerType: 'facebook', providerId: 'facebook.v2.com',
  })
  assert.deepStrictEqual(oauth.providerProfile('apple'), {
    method: 'apple', label: 'Apple', providerType: 'apple', providerId: 'apple.com',
  })
  assert.strictEqual(oauth.providerProfile('apple.com'), null)
  assert.strictEqual(oauth.providerProfile('unknown'), null)
})

test('provider state payload round-trips nonce and redirect URI', () => {
  const payload = oauth.buildProviderStatePayload('inner-state', 'https://local.mypikpak.com/auth')
  assert.deepStrictEqual(oauth.parseProviderStatePayload(payload), {
    state: 'inner-state',
    redirectUri: 'https://local.mypikpak.com/auth',
  })
  assert.strictEqual(oauth.parseProviderStatePayload('not-json'), null)
  assert.strictEqual(oauth.parseProviderStatePayload(encodeURIComponent(JSON.stringify({ state: 'x' }))), null)
})

test('provider/uri request shape (decoded query values)', () => {
  const req = {
    providerId: 'google.com',
    redirectUri: 'https://local.mypikpak.com/auth',
    state: 'abc123state',
    codeChallenge: 'challenge-value_xyz',
    codeChallengeMethod: 'S256',
  }
  const built = oauth.buildProviderUriRequest(req)
  const url = new URL(built.url)
  assert.strictEqual(url.host, 'user.mypikpak.com')
  assert.strictEqual(url.pathname, '/v1/auth/provider/uri')
 // Compare decoded values; bracketed keys are percent-encoded by URLSearchParams.
  assert.strictEqual(url.searchParams.get('client_id'), 'YvtoWO6GNHiuCl7x')
  assert.strictEqual(url.searchParams.get('provider_id'), 'google.com')
  assert.strictEqual(url.searchParams.get('redirect_uri'), 'https://local.mypikpak.com/auth')
  assert.strictEqual(url.searchParams.get('state'), 'abc123state')
  assert.strictEqual(url.searchParams.get('other_params[code_challenge]'), 'challenge-value_xyz')
  assert.strictEqual(url.searchParams.get('other_params[code_challenge_method]'), 'S256')
})

test('provider/uri omits PKCE when challenge is empty', () => {
  const built = oauth.buildProviderUriRequest({
    providerId: 'google.com',
    redirectUri: 'https://local.mypikpak.com/auth',
    state: 'abc123state',
  })
  const url = new URL(built.url)
  assert.strictEqual(url.searchParams.get('other_params[code_challenge]'), null)
  assert.strictEqual(url.searchParams.get('other_params[code_challenge_method]'), null)
})

test('provider/token request has no PKCE for Google', () => {
  const built = oauth.buildProviderTokenRequest({
    providerCode: 'google-code',
    providerId: 'google.com',
    redirectUri: 'https://local.mypikpak.com/auth',
  })
  assert.strictEqual(built.url, 'https://user.mypikpak.com/v1/auth/provider/token')
  const obj = JSON.parse(built.body)
  assert.strictEqual(obj.client_id, 'YvtoWO6GNHiuCl7x')
  assert.strictEqual(obj.provider_id, 'google.com')
  assert.strictEqual(obj.provider_redirect_uri, 'https://local.mypikpak.com/auth')
  assert.strictEqual(obj.provider_code, 'google-code')
  assert.ok(!('code_verifier' in obj))
  assert.ok(!('provider_params' in obj))
})

test('provider/token request uses Apple id token without provider code', () => {
  const built = oauth.buildProviderTokenRequest({
    providerIdToken: 'apple-id-token',
    providerId: 'apple.com',
    redirectUri: 'https://local.mypikpak.com/auth',
  })
  const obj = JSON.parse(built.body)
  assert.strictEqual(obj.provider_id, 'apple.com')
  assert.strictEqual(obj.provider_id_token, 'apple-id-token')
  assert.ok(!('provider_code' in obj))
})

test('signin/with/provider request exchanges provider_token for PikPak tokens', () => {
  const built = oauth.buildSignInWithProviderRequest('provider-secret')
  assert.strictEqual(built.url, 'https://user.mypikpak.com/v1/auth/signin/with/provider')
  assert.strictEqual(built.method, 'POST')
  const obj = JSON.parse(built.body)
  assert.strictEqual(obj.client_id, 'YvtoWO6GNHiuCl7x')
  assert.strictEqual(obj.provider_token, 'provider-secret')
})

test('device-code QR login request shapes', () => {
  const code = oauth.buildDeviceCodeRequest()
  assert.strictEqual(code.url, 'https://user.mypikpak.com/v1/auth/device/code')
  assert.strictEqual(code.method, 'POST')
  assert.deepStrictEqual(JSON.parse(code.body), { client_id: 'YvtoWO6GNHiuCl7x' })

  const token = oauth.buildDeviceTokenRequest('device-secret')
  assert.strictEqual(token.url, 'https://user.mypikpak.com/v1/auth/token')
  const body = JSON.parse(token.body)
  assert.strictEqual(body.client_id, 'YvtoWO6GNHiuCl7x')
  assert.strictEqual(body.grant_type, 'urn:ietf:params:oauth:grant-type:device_code')
  assert.strictEqual(body.device_code, 'device-secret')
})

test('provider callback parser validates callback and encoded state', () => {
  const statePayload = oauth.buildProviderStatePayload('inner-state', oauth.oAuthRedirectUri)
  const result = oauth.parseProviderCallback(
    `${oauth.oAuthRedirectUri}?code=provider-code&state=${encodeURIComponent(statePayload)}`,
    { profile: oauth.providerProfile('google'), statePayload, redirectUri: oauth.oAuthRedirectUri }
  )
  assert.deepStrictEqual(result, { ok: true, providerCode: 'provider-code', providerIdToken: '' })

  const wrongState = oauth.parseProviderCallback(
    `${oauth.oAuthRedirectUri}?code=provider-code&state=${encodeURIComponent(oauth.buildProviderStatePayload('wrong', oauth.oAuthRedirectUri))}`,
    { profile: oauth.providerProfile('google'), statePayload, redirectUri: oauth.oAuthRedirectUri }
  )
  assert.deepStrictEqual(wrongState, { ok: false, code: 'oauth_state_mismatch', reason: 'provider login state mismatch' })

  const wrongCallback = oauth.parseProviderCallback(
    `https://example.com/auth?code=provider-code&state=${encodeURIComponent(statePayload)}`,
    { profile: oauth.providerProfile('google'), statePayload, redirectUri: oauth.oAuthRedirectUri }
  )
  assert.deepStrictEqual(wrongCallback, { ok: false, code: 'oauth_invalid_callback', reason: 'provider login callback mismatch' })
})

test('provider callback parser maps Facebook cancellation and Apple id token', () => {
  const statePayload = oauth.buildProviderStatePayload('inner-state', oauth.oAuthRedirectUri)
  const state = encodeURIComponent(statePayload)
  const facebook = oauth.parseProviderCallback(
    `${oauth.oAuthRedirectUri}?error=access_denied&error_reason=user_denied&state=${state}`,
    { profile: oauth.providerProfile('facebook'), statePayload, redirectUri: oauth.oAuthRedirectUri }
  )
  assert.deepStrictEqual(facebook, { ok: false, code: 'oauth_cancelled', reason: 'provider login cancelled' })

  const apple = oauth.parseProviderCallback(
    `${oauth.oAuthRedirectUri}?code=apple-code&id_token=apple-id-token&state=${state}`,
    { profile: oauth.providerProfile('apple'), statePayload, redirectUri: oauth.oAuthRedirectUri }
  )
  assert.deepStrictEqual(apple, { ok: true, providerCode: '', providerIdToken: 'apple-id-token' })

  const missingAppleToken = oauth.parseProviderCallback(
    `${oauth.oAuthRedirectUri}?code=apple-code&state=${state}`,
    { profile: oauth.providerProfile('apple'), statePayload, redirectUri: oauth.oAuthRedirectUri }
  )
  assert.deepStrictEqual(missingAppleToken, { ok: false, code: 'oauth_invalid_response', reason: 'provider login response missing id token' })
})

test('OAuth client constants match desktop', () => {
  assert.strictEqual(oauth.oAuthClientId, 'YvtoWO6GNHiuCl7x')
  assert.strictEqual(oauth.oAuthRedirectUri, 'https://local.mypikpak.com/auth')
})

test('legacy Android password and provider-id override metadata is absent', () => {
  const secrets = require('../services/api/secrets')
  const source = require('node:fs').readFileSync(require.resolve('../services/api/secrets'), 'utf8')
  assert.ok(!('androidClientId' in secrets))
  assert.ok(!('androidClientSecret' in secrets))
  assert.ok(!('oAuthProviderId' in secrets))
  assert.doesNotMatch(source, /PIKPAK_ANDROID_CLIENT_ID|PIKPAK_ANDROID_CLIENT_SECRET|PIKPAK_OAUTH_PROVIDER_ID/)
})

test('password login uses current JSON signin request without client secret', () => {
  const req = oauth.buildLoginRequest('u', 'p')
  assert.strictEqual(req.url, 'https://user.mypikpak.com/v1/auth/signin')
  assert.strictEqual(req.headers['Content-Type'], 'application/json')
  assert.deepStrictEqual(JSON.parse(req.body), {
    client_id: 'YvtoWO6GNHiuCl7x',
    username: 'u',
    password: 'p',
  })
  assert.ok(!('X-Device-ID' in req.headers))
  assert.doesNotMatch(req.body, /client_secret|grant_type/)
})

test('password captcha meta follows phone, email, and username account shapes', () => {
  assert.deepStrictEqual(oauth.captchaMetaForAccount('+6591234567'), { phone_number: '+6591234567' })
  assert.deepStrictEqual(oauth.captchaMetaForAccount('user@example.com'), { email: 'user@example.com' })
  assert.deepStrictEqual(oauth.captchaMetaForAccount('plain-user'), { username: 'plain-user' })
})
