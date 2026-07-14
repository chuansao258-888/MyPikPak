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
  const req = buildCaptchaInitRequest({
    action: 'POST:/drive/v1/files',
    deviceId,
    userId: 'u1',
    previousCaptchaToken: '',
    meta: { email: 'user@example.com', ignored: 'must-not-pass' },
  })
  assert.strictEqual(req.url, 'https://user.mypikpak.com/v1/shield/captcha/init')
  const obj = JSON.parse(req.body)
  assert.strictEqual(obj.action, 'POST:/drive/v1/files')
  assert.strictEqual(obj.device_id, 'abcdef0123456789abcdef0123456789')
  assert.strictEqual(obj.meta.client_version, '0.0.1')
  assert.strictEqual(obj.meta.package_name, 'mypikpak.com')
  assert.strictEqual(obj.meta.email, 'user@example.com')
  assert.ok(!('ignored' in obj.meta))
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

test('a refresh token with no provider expiry remains resumable', () => {
  const mgr = new AuthManager()
  mgr.setTokens({ access: 'a', refresh: 'r', accessExpiresAt: 1, refreshExpiresAt: 0 })
  assert.strictEqual(mgr.isRefreshExpired(), false)
})

function jsonResponse(status, doc) {
  return {
    ok: status >= 200 && status < 300,
    status,
    text: async () => JSON.stringify(doc),
  }
}

function expiredTokens() {
  return {
    access: 'expired-access',
    refresh: 'refresh-token',
    accessExpiresAt: 1,
    refreshExpiresAt: Math.floor(Date.now() / 1000) + 3600,
  }
}

test('concurrent refreshes in one auth epoch share a single request', async () => {
  let release
  let calls = 0
  const pending = new Promise(resolve => { release = resolve })
  const mgr = new AuthManager(null, {
    fetch: async () => {
      calls += 1
      await pending
      return jsonResponse(200, { access_token: 'fresh-access', expires_in: 3600 })
    },
  })
  mgr.setTokens(expiredTokens())

  const first = mgr.refresh()
  const second = mgr.refresh()
  assert.strictEqual(first, second)
  release()

  const [a, b] = await Promise.all([first, second])
  assert.strictEqual(calls, 1)
  assert.strictEqual(a.access, 'fresh-access')
  assert.strictEqual(b.access, 'fresh-access')
})

test('a failed refresh clears single-flight state so the next attempt can retry', async () => {
  let calls = 0
  const mgr = new AuthManager(null, {
    fetch: async () => {
      calls += 1
      if (calls === 1) return jsonResponse(503, { error: 'temporarily unavailable' })
      return jsonResponse(200, { access_token: 'fresh-access', expires_in: 3600 })
    },
  })
  mgr.setTokens(expiredTokens())

  await assert.rejects(mgr.refresh(), error => error.code === 'refresh_failed')
  const tokens = await mgr.refresh()
  assert.strictEqual(calls, 2)
  assert.strictEqual(tokens.access, 'fresh-access')
})

test('refresh errors redact provider camel-case token labels', async () => {
  const mgr = new AuthManager(null, {
    fetch: async () => jsonResponse(400, {
      error: 'invalid refresh token; RefreshToken secret-token-value-123456',
    }),
  })
  mgr.setTokens(expiredTokens())

  await assert.rejects(
    mgr.refresh(),
    (error) => error.code === 'refresh_failed' &&
      !error.message.includes('secret-token-value-123456') &&
      error.message.includes('[redacted]')
  )
})

test('logout invalidates an in-flight refresh and prevents late token persistence', async () => {
  let release
  let saved = 0
  const pending = new Promise(resolve => { release = resolve })
  const store = {
    load: () => null,
    save: () => { saved += 1 },
    clear: () => {},
  }
  const mgr = new AuthManager(store, {
    fetch: async () => {
      await pending
      return jsonResponse(200, { access_token: 'late-access', expires_in: 3600 })
    },
  })
  mgr.setTokens(expiredTokens())
  saved = 0

  const refresh = mgr.refresh()
  mgr.logout()
  release()

  await assert.rejects(refresh, error => error.code === 'auth_session_changed')
  assert.strictEqual(saved, 0)
  assert.strictEqual(mgr.tokens, null)
})

test('captcha tokens are rejected when they belong to an old auth epoch', () => {
  const mgr = new AuthManager()
  mgr.setTokens(expiredTokens())
  const oldEpoch = mgr.authEpoch
  mgr.logout()

  assert.strictEqual(mgr.setCaptchaToken('late-captcha', 300, oldEpoch), false)
  assert.strictEqual(mgr.captchaToken, '')
})

test('new-session persistence failure leaves tokens and auth epoch unchanged', () => {
  const mgr = new AuthManager({
    load: () => null,
    save: () => { throw new Error('sensitive storage detail') },
  })

  assert.throws(
    () => mgr.setTokens(expiredTokens()),
    error => error.code === 'token_persist_failed' && error.message === 'token persistence failed'
  )
  assert.strictEqual(mgr.tokens, null)
  assert.strictEqual(mgr.authEpoch, 0)
})

test('refresh persistence failure keeps the previous token set active', async () => {
  const previous = expiredTokens()
  const mgr = new AuthManager({
    load: () => previous,
    save: () => { throw new Error('sensitive storage detail') },
  }, {
    fetch: async () => jsonResponse(200, { access_token: 'unpersisted-access', expires_in: 3600 }),
  })

  await assert.rejects(mgr.refresh(), error => error.code === 'refresh_persist_failed')
  assert.strictEqual(mgr.tokens, previous)
  assert.strictEqual(mgr.accessToken, 'expired-access')
})

test('logout persistence failure keeps the current session active and reports a stable code', () => {
  const previous = expiredTokens()
  const mgr = new AuthManager({
    load: () => previous,
    clear: () => { throw new Error('sensitive storage detail') },
  })

  assert.throws(
    () => mgr.logout(),
    error => error.code === 'logout_persist_failed' && error.message === 'logout persistence failed'
  )
  assert.strictEqual(mgr.tokens, previous)
  assert.strictEqual(mgr.authEpoch, 0)
})
