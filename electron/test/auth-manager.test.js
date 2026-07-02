const test = require('node:test')
const assert = require('node:assert')
const am = require('../services/api/auth-manager')
const { AuthManager, apiDeviceId, userIdFromAccessToken, buildRefreshRequest, buildCaptchaInitRequest } = am
const { sign } = require('../services/api/captcha-signer')

// buildRefreshRequest / buildCaptchaInitRequest are static helpers ported from
// AuthManager.cpp; the network refresh() / requestCaptchaToken() paths are
// exercised against the live API in step 1.5, not here.

test('apiDeviceId drops the prefix and truncates to 32 chars', () => {
  assert.strictEqual(apiDeviceId('wdi10.abcdef0123456789abcdef0123456789'), 'abcdef0123456789abcdef0123456789')
  assert.strictEqual(apiDeviceId('noprefixjusthex1234567890123456789012'), 'noprefixjusthex1234567890123456789012'.slice(0, 32))
})

test('userIdFromAccessToken reads sub from a base64url JWT payload', () => {
  const payload = Buffer.from(JSON.stringify({ sub: 'user-42' })).toString('base64url')
  const jwt = `hdr.${payload}.sig`
  assert.strictEqual(userIdFromAccessToken(jwt), 'user-42')
})

test('userIdFromAccessToken returns empty on a malformed token', () => {
  assert.strictEqual(userIdFromAccessToken('not-a-jwt'), '')
  assert.strictEqual(userIdFromAccessToken('hdr.!!!.sig'), '')
})

test('buildRefreshRequest url and grant', () => {
  const req = buildRefreshRequest('rtok')
  assert.strictEqual(req.url, 'https://user.mypikpak.com/v1/auth/token')
  assert.strictEqual(req.headers['Content-Type'], 'application/json')
  const obj = JSON.parse(req.body)
  assert.strictEqual(obj.grant_type, 'refresh_token')
  assert.strictEqual(obj.refresh_token, 'rtok')
  assert.strictEqual(obj.client_id, 'YvtoWO6GNHiuCl7x')
})

// The captcha-init builder links the migrated signer into auth — a wrong sign
// here breaks every shielded (list/trash) request. Assert the embedded
// captcha_sign matches the signer directly.
test('buildCaptchaInitRequest embeds a correct captcha_sign', () => {
  const deviceId = 'wdi10.abcdef0123456789abcdef0123456789'
  const req = buildCaptchaInitRequest({ action: 'POST:/drive/v1/files', deviceId, userId: 'u1', previousCaptchaToken: '' })
  assert.strictEqual(req.url, 'https://user.mypikpak.com/v1/shield/captcha/init')
  const obj = JSON.parse(req.body)
  assert.strictEqual(obj.action, 'POST:/drive/v1/files')
  assert.strictEqual(obj.device_id, 'abcdef0123456789abcdef0123456789')
  assert.strictEqual(obj.meta.client_version, '0.0.1')
  assert.strictEqual(obj.meta.package_name, 'mypikpak.com')
  assert.strictEqual(
    obj.meta.captcha_sign,
    sign('YvtoWO6GNHiuCl7x', '0.0.1', 'mypikpak.com', 'abcdef0123456789abcdef0123456789', '1781604467248')
  )
})

test('token expiry uses a 60s skew margin', () => {
  // isAccessExpired: now() >= accessExpiresAt - 60. With accessExpiresAt=1000,
  // the boundary is at clock=940: 939 -> valid, 940 -> expired.
  const mgr = new AuthManager()
  mgr.setTokens({ access: 'a', refresh: 'r', accessExpiresAt: 1000, refreshExpiresAt: 2000 })
  const nowOrig = Date.now
  try {
    Date.now = () => 939 * 1000
    assert.ok(!mgr.isAccessExpired())
    Date.now = () => 940 * 1000
    assert.ok(mgr.isAccessExpired())
    Date.now = () => 2000 * 1000
    assert.ok(mgr.isRefreshExpired())
  } finally {
    Date.now = nowOrig
  }
})

test('applyAuth merges bearer, device id, and captcha token headers', () => {
  const mgr = new AuthManager()
  mgr.setTokens({ access: 'tok', refresh: 'r', accessExpiresAt: 1e12, refreshExpiresAt: 1e12 })
  mgr.setDeviceId('wdi10.abcdef0123456789abcdef0123456789')
  mgr.setCaptchaToken('ctok')
  const out = mgr.applyAuth({ 'X-Custom': '1' })
  assert.strictEqual(out.Authorization, 'Bearer tok')
  assert.strictEqual(out['X-Device-ID'], 'abcdef0123456789abcdef0123456789')
  assert.strictEqual(out['x-captcha-token'], 'ctok')
  assert.strictEqual(out['X-Custom'], '1')
})

test('AuthManager loads tokens from the store on construction', () => {
  const store = { load: () => ({ access: 'loaded', refresh: 'r', accessExpiresAt: 1e12, refreshExpiresAt: 1e12 }) }
  const mgr = new AuthManager(store)
  assert.strictEqual(mgr.tokens.access, 'loaded')
})
