'use strict'

const test = require('node:test')
const assert = require('node:assert/strict')
const {
  PikPakApiTransport,
  failoverUrls,
  sanitizeErrorReason,
} = require('../services/api/pikpak-api-transport')

function response(status, body = {}, headers = {}) {
  return {
    ok: status >= 200 && status < 300,
    status,
    text: async () => typeof body === 'string' ? body : JSON.stringify(body),
    headers: { get: (name) => headers[String(name).toLowerCase()] || null },
  }
}

test('429 exposes Retry-After without retrying inside the transport', async () => {
  const auth = fakeAuth()
  let calls = 0
  const transport = new PikPakApiTransport(auth, {
    fetch: async () => {
      calls += 1
      return response(429, { error: 'rate limited' }, { 'retry-after': '17' })
    },
  })
  await assert.rejects(
    transport.request({
      url: 'https://api-drive.mypikpak.com/drive/v1/files',
      operation: 'listFiles',
    }),
    (error) => error.code === 'api_http_429' && error.status === 429 && error.retryAfterSeconds === 17
  )
  assert.equal(calls, 1)
})

test('an aborted GET does not fail over and returns a stable code', async () => {
  const auth = fakeAuth()
  const controller = new AbortController()
  let calls = 0
  const transport = new PikPakApiTransport(auth, {
    fetch: async () => {
      calls += 1
      controller.abort()
      const error = new Error('aborted with secret URL https://secret.invalid')
      error.name = 'AbortError'
      throw error
    },
  })
  await assert.rejects(
    transport.request({
      url: 'https://api-drive.mypikpak.com/drive/v1/files',
      operation: 'listFiles',
      signal: controller.signal,
    }),
    (error) => error.code === 'request_aborted' && !error.message.includes('secret.invalid')
  )
  assert.equal(calls, 1)
})

function fakeAuth(overrides = {}) {
  const auth = {
    accessToken: 'old-token',
    deviceId: 'wdi10.abcdef0123456789abcdef0123456789',
    captchaToken: '',
    authEpoch: 3,
    refreshCalls: 0,
    hasValidAccessToken: () => true,
    isRefreshExpired: () => false,
    refresh: async () => {
      auth.refreshCalls += 1
      auth.accessToken = 'refreshed-token'
    },
    buildHeaders: (headers, options = {}) => ({
      ...headers,
      ...(options.authorization && auth.accessToken ? { Authorization: `Bearer ${auth.accessToken}` } : {}),
      'X-Device-ID': 'abcdef0123456789abcdef0123456789',
      ...(options.captcha && auth.captchaToken ? { 'x-captcha-token': auth.captchaToken } : {}),
    }),
    setCaptchaToken: (token) => { auth.captchaToken = token },
    initCaptcha: async () => ({ captchaToken: 'captcha-token', expiresIn: 60 }),
    ...overrides,
  }
  return auth
}

test('GET failover preserves path/query across the approved host order', () => {
  assert.deepEqual(failoverUrls('https://api-drive.mypikpak.com/drive/v1/files?limit=2', 'GET'), [
    'https://api-drive.mypikpak.com/drive/v1/files?limit=2',
    'https://api-drive.mypikpak.net/drive/v1/files?limit=2',
    'https://api-drive.pickpackapp.com/drive/v1/files?limit=2',
  ])
  assert.deepEqual(failoverUrls('https://api-drive.mypikpak.com/drive/v1/files', 'POST'), [
    'https://api-drive.mypikpak.com/drive/v1/files',
  ])
})

test('expired preflight refreshes before sending and applies unified headers', async () => {
  const auth = fakeAuth({ hasValidAccessToken: () => false })
  const calls = []
  const transport = new PikPakApiTransport(auth, {
    fetch: async (url, options) => {
      calls.push({ url, options })
      return response(200, { ok: true })
    },
  })
  await transport.request({ url: 'https://user.mypikpak.com/v1/user/me', operation: 'me' })
  assert.equal(auth.refreshCalls, 1)
  assert.equal(calls[0].options.headers.Authorization, 'Bearer refreshed-token')
  assert.equal(calls[0].options.headers['X-Device-ID'], 'abcdef0123456789abcdef0123456789')
})

test('expected auth epoch prevents a cloud mutation from crossing account sessions', async () => {
  const auth = fakeAuth()
  let calls = 0
  const transport = new PikPakApiTransport(auth, {
    fetch: async () => {
      calls += 1
      auth.authEpoch += 1
      return response(200, { task: { id: 'task-1' } })
    },
  })
  await assert.rejects(
    transport.request({
      url: 'https://api-drive.mypikpak.com/drive/v1/files',
      method: 'POST',
      operation: 'offlineAdd',
      expectedAuthEpoch: 3,
    }),
    error => error.code === 'auth_session_changed'
  )
  assert.strictEqual(calls, 1)

  const stale = new PikPakApiTransport(auth, { fetch: async () => { calls += 1; return response(200) } })
  await assert.rejects(
    stale.request({
      url: 'https://api-drive.mypikpak.com/drive/v1/files',
      method: 'POST',
      operation: 'offlineAdd',
      expectedAuthEpoch: 3,
    }),
    error => error.code === 'auth_session_changed'
  )
  assert.strictEqual(calls, 1)
})

test('401 from an old token replays with the newer token without refreshing', async () => {
  const auth = fakeAuth()
  const headers = []
  let attempt = 0
  const transport = new PikPakApiTransport(auth, {
    fetch: async (_url, options) => {
      headers.push(options.headers.Authorization)
      attempt += 1
      if (attempt === 1) {
        auth.accessToken = 'rotated-token'
        return response(401, { error: 'unauthorized' })
      }
      return response(200, { ok: true })
    },
  })
  await transport.request({ url: 'https://user.mypikpak.com/v1/user/me', operation: 'me' })
  assert.deepEqual(headers, ['Bearer old-token', 'Bearer rotated-token'])
  assert.equal(auth.refreshCalls, 0)
})

test('401 refreshes once and a second 401 does not loop', async () => {
  const auth = fakeAuth()
  let calls = 0
  const transport = new PikPakApiTransport(auth, {
    fetch: async () => {
      calls += 1
      return response(401, { error: 'still unauthorized' })
    },
  })
  await assert.rejects(
    transport.request({ url: 'https://user.mypikpak.com/v1/user/me', operation: 'me' }),
    (error) => error.code === 'api_http_401'
  )
  assert.equal(auth.refreshCalls, 1)
  assert.equal(calls, 2)
})

test('GET fails over on network errors and 5xx', async () => {
  const auth = fakeAuth()
  const calls = []
  const transport = new PikPakApiTransport(auth, {
    fetch: async (url) => {
      calls.push(url)
      if (calls.length === 1) throw new Error('socket includes https://secret.invalid/?access_token=x')
      if (calls.length === 2) return response(503, { error: 'temporary' })
      return response(200, { files: [] })
    },
  })
  const raw = await transport.request({
    url: 'https://api-drive.mypikpak.com/drive/v1/files?limit=2',
    operation: 'listFiles',
  })
  assert.deepEqual(JSON.parse(raw), { files: [] })
  assert.deepEqual(calls.map((url) => new URL(url).host), [
    'api-drive.mypikpak.com',
    'api-drive.mypikpak.net',
    'api-drive.pickpackapp.com',
  ])
})

test('mutation network uncertainty is never replayed across hosts', async () => {
  const auth = fakeAuth()
  let calls = 0
  const transport = new PikPakApiTransport(auth, {
    fetch: async () => {
      calls += 1
      throw new Error('connection reset')
    },
  })
  await assert.rejects(transport.request({
    url: 'https://api-drive.mypikpak.com/drive/v1/files',
    method: 'POST',
    operation: 'mkdir',
    body: '{}',
  }), (error) => error.code === 'api_network_error')
  assert.equal(calls, 1)
})

test('captcha rejection acquires one token and replays the request once', async () => {
  const auth = fakeAuth()
  const seen = []
  let requests = 0
  const coordinator = {
    request: async ({ key, init }) => {
      seen.push(key)
      return init()
    },
  }
  const transport = new PikPakApiTransport(auth, {
    captchaCoordinator: coordinator,
    fetch: async (_url, options) => {
      requests += 1
      if (requests === 1) return response(403, { error_code: 'captcha_required' })
      assert.equal(options.headers['x-captcha-token'], 'captcha-token')
      return response(200, { files: [] })
    },
  })
  await transport.request({
    url: 'https://api-drive.mypikpak.com/drive/v1/files',
    operation: 'listFiles',
    captchaAction: 'GET:/drive/v1/files',
  })
  assert.equal(requests, 2)
  assert.equal(seen.length, 1)
  assert.equal(auth.captchaToken, 'captcha-token')
})

test('a second captcha rejection fails without another init or request replay', async () => {
  let requests = 0
  let captchaInits = 0
  const auth = fakeAuth()
  auth.initCaptcha = async () => {
    captchaInits += 1
    return { captchaToken: 'ctok', expiresIn: 300 }
  }
  const transport = new PikPakApiTransport(auth, {
    fetch: async () => {
      requests += 1
      return response(403, { error_code: 'captcha_required' })
    },
  })

  await assert.rejects(
    transport.request({
      url: 'https://api-drive.mypikpak.com/drive/v1/files',
      method: 'POST',
      operation: 'mkdir',
      captchaAction: 'POST:/drive/v1/files',
    }),
    error => error.code === 'api_http_403'
  )
  assert.strictEqual(requests, 2)
  assert.strictEqual(captchaInits, 1)
})

test('upload probe composes preflight refresh, one 401 recovery, and one captcha recovery', async () => {
  const auth = fakeAuth({ hasValidAccessToken: () => false })
  const headers = []
  let requests = 0
  const transport = new PikPakApiTransport(auth, {
    fetch: async (_url, options) => {
      requests += 1
      headers.push(options.headers)
      if (requests === 1) return response(401, { error: 'expired' })
      if (requests === 2) return response(403, { error_code: 'captcha_required' })
      return response(200, { file: { id: 'f1', phase: 'PHASE_TYPE_COMPLETE' } })
    },
  })

  const raw = await transport.request({
    url: 'https://api-drive.mypikpak.com/drive/v1/files',
    method: 'POST',
    operation: 'uploadProbe',
    captchaAction: 'POST:/drive/v1/files',
    body: '{}',
  })

  assert.strictEqual(JSON.parse(raw).file.id, 'f1')
  assert.strictEqual(auth.refreshCalls, 2)
  assert.strictEqual(requests, 3)
  assert.strictEqual(headers[2]['x-captcha-token'], 'captcha-token')
})

test('public errors redact URLs, token-like fields, and line breaks', () => {
  const reason = sanitizeErrorReason('bad\naccess_token=secret https://cdn.example/file?code=abc C:\\Users\\name\\private.bin')
  assert.equal(reason.includes('secret'), false)
  assert.equal(reason.includes('cdn.example'), false)
  assert.equal(reason.includes('Users\\name'), false)
  assert.equal(reason.includes('\n'), false)
})

test('public errors redact provider camel-case token labels followed by whitespace', () => {
  const raw = 'invalid refresh token; RefreshToken secret-token-value-123456'
  const sanitized = sanitizeErrorReason(raw)
  assert.doesNotMatch(sanitized, /secret-token-value-123456/)
  assert.match(sanitized, /RefreshToken \[redacted\]/)
})
