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

test('extractProviderCode basic + state check + missing', () => {
  assert.strictEqual(
    oauth.extractProviderCode('https://local.mypikpak.com/auth?code=ABCsecretCODE&state=mystate123'),
    'ABCsecretCODE'
  )
  assert.strictEqual(
    oauth.extractProviderCode('https://local.mypikpak.com/auth?code=ABC&state=good', 'good'),
    'ABC'
  )
  assert.strictEqual(
    oauth.extractProviderCode('https://local.mypikpak.com/auth?code=ABC&state=good', 'bad'),
    ''
  )
  assert.strictEqual(oauth.extractProviderCode('https://local.mypikpak.com/auth?state=x'), '')
  assert.strictEqual(oauth.extractProviderCode('not a url'), '')
})

test('OAuth client constants match desktop', () => {
  assert.strictEqual(oauth.oAuthClientId, 'YvtoWO6GNHiuCl7x')
  assert.strictEqual(oauth.oAuthRedirectUri, 'https://local.mypikpak.com/auth')
  assert.strictEqual(oauth.oAuthProviderId, 'google.com')
})

test('password login request url, grant, client_id, device header', () => {
  const req = oauth.buildLoginRequest('u', 'p', 'dev1', '123')
  assert.strictEqual(req.url, 'https://user.mypikpak.com/v1/auth/token')
  assert.ok(req.body.includes('grant_type=password'))
  assert.ok(req.body.includes('client_id=YNxGb9QS2hGV9uK1PjJRYgYGQ'))
  assert.ok(req.body.includes('username=u'))
  assert.strictEqual(req.headers['X-Device-ID'], 'dev1')
})
