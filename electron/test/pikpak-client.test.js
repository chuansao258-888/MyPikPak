const test = require('node:test')
const assert = require('node:assert')
const {
  PikPakClient,
  captchaActionForMutation,
  ACTIVE_TASK_PHASES,
  COMPLETED_TASK_PHASES,
} = require('../services/api/pikpak-client')
const { AuthManager } = require('../services/api/auth-manager')
const oauth = require('../services/api/oauth')

// Drives the orchestration with a stubbed AuthManager and a recorded fetch.
// Captures request URLs/methods/bodies so the captcha-retry + auth-refresh
// control flow is locked without hitting the live PikPak API.

function makeAuth() {
  const a = new AuthManager()
  a.setTokens({ access: 'tok', refresh: 'rtok', accessExpiresAt: 1e12, refreshExpiresAt: 1e12 })
  a.setDeviceId('wdi10.abcdef0123456789abcdef0123456789')
  return a
}

// A fake fetch that responds in sequence to matched (method,path) calls.
function makeFetch(responses) {
  const calls = []
  const fn = async (url, opts) => {
    const method = (opts && opts.method) || 'GET'
    let u
    try {
      u = new URL(url)
    } catch {
      u = { pathname: url, search: '' }
    }
    calls.push({ method, path: u.pathname, url, body: opts && opts.body, headers: (opts && opts.headers) || {} })
    const key = `${method} ${u.pathname}`
    const handler = responses[key] || responses[url]
    if (!handler) throw new Error(`unexpected fetch ${key}`)
    const out = typeof handler === 'function' ? handler(opts && opts.body) : handler
    return {
      ok: out.status >= 200 && out.status < 300,
      status: out.status,
      text: async () => out.body,
    }
  }
  fn.calls = calls
  return fn
}

test('requestUploadProbe delegates authenticated recovery policy to PikPakApiTransport', async () => {
  const calls = []
  const client = new PikPakClient(makeAuth(), null, {
    transport: {
      request: async (descriptor) => {
        calls.push(descriptor)
        return JSON.stringify({ file: { id: 'f1', phase: 'PHASE_TYPE_COMPLETE' } })
      },
    },
  })
  const controller = new AbortController()
  const request = {
    url: 'https://api-drive.mypikpak.com/drive/v1/files',
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: '{}',
  }

  const raw = await client.requestUploadProbe(request, controller.signal)

  assert.strictEqual(JSON.parse(raw).file.id, 'f1')
  assert.deepStrictEqual(calls, [{
    ...request,
    signal: controller.signal,
    operation: 'uploadProbe',
    captchaAction: 'POST:/drive/v1/files',
  }])
})

test('batch mutations issue one request and preserve partial failure ids', async () => {
  const calls = []
  const client = new PikPakClient(makeAuth(), null, {
    transport: {
      request: async (descriptor) => {
        calls.push(descriptor)
        return JSON.stringify({ succeeded: 2, failedIds: ['f2'] })
      },
    },
  })
  const result = await client.batchTrash(['f1', 'f2', 'f3'])
  assert.deepStrictEqual(result, { requested: 3, succeeded: 2, failedIds: ['f2'] })
  assert.strictEqual(calls.length, 1)
  assert.strictEqual(new URL(calls[0].url).pathname, '/drive/v1/files:batchTrash')
  assert.deepStrictEqual(JSON.parse(calls[0].body), { ids: ['f1', 'f2', 'f3'] })
})

test('each batch mutation route issues exactly one drive request', async () => {
  const calls = []
  const client = new PikPakClient(makeAuth(), null, {
    transport: {
      request: async (descriptor) => {
        calls.push(descriptor)
        return JSON.stringify({})
      },
    },
  })
  const routes = [
    ['batchMove', () => client.batchMove(['f1', 'f2'], 'dest'), '/drive/v1/files:batchMove'],
    ['batchCopy', () => client.batchCopy(['f1', 'f2'], 'dest'), '/drive/v1/files:batchCopy'],
    ['batchStar', () => client.batchStar(['f1', 'f2'], true), '/drive/v1/files:star'],
    ['batchTrash', () => client.batchTrash(['f1', 'f2']), '/drive/v1/files:batchTrash'],
    ['batchUntrash', () => client.batchUntrash(['f1', 'f2']), '/drive/v1/files:batchUntrash'],
    ['batchDelete', () => client.batchDelete(['f1', 'f2']), '/drive/v1/files:batchDelete'],
  ]
  for (const [name, call, expectedPath] of routes) {
    const before = calls.length
    const result = await call()
    assert.deepStrictEqual(result, { requested: 2, succeeded: 2, failedIds: [] }, name)
    assert.equal(calls.length, before + 1, name)
    assert.equal(new URL(calls.at(-1).url).pathname, expectedPath, name)
  }
})

test('listFiles parses a successful page and applies auth headers', async () => {
  const auth = makeAuth()
  const client = new PikPakClient(auth)
  const origFetch = global.fetch
  const fetchMock = makeFetch({
    'GET /drive/v1/files': {
      status: 200,
      body: JSON.stringify({ files: [{ id: 'f1', name: 'A', kind: 'drive#file', size: '10', modified_time: '1718955000' }], next_page_token: 'p2' }),
    },
  })
  global.fetch = fetchMock
  try {
    const r = await client.listFiles('root', '')
    assert.strictEqual(r.files.length, 1)
    assert.strictEqual(r.files[0].id, 'f1')
    assert.strictEqual(r.nextPageToken, 'p2')
    assert.strictEqual(fetchMock.calls.length, 1)
    assert.strictEqual(fetchMock.calls[0].method, 'GET')
  } finally {
    global.fetch = origFetch
  }
})

test('listFiles retries once after a captcha challenge', async () => {
  const auth = makeAuth()
  const client = new PikPakClient(auth)
  const origFetch = global.fetch
  let attempt = 0
  const fetchMock = makeFetch({
    'GET /drive/v1/files': () => {
      attempt++
      if (attempt === 1) {
        return { status: 403, body: JSON.stringify({ error_code: 'captcha_required', error_description: 'need captcha' }) }
      }
      return { status: 200, body: JSON.stringify({ files: [], next_page_token: '' }) }
    },
    'POST /v1/shield/captcha/init': { status: 200, body: JSON.stringify({ captcha_token: 'CTOK', expires_in: 300 }) },
  })
  global.fetch = fetchMock
  try {
    const r = await client.listFiles('root', '')
    assert.strictEqual(r.files.length, 0)
    // list -> captcha(403) -> captcha init -> list(retry) => 2 list + 1 init
    assert.strictEqual(fetchMock.calls.length, 3)
    assert.strictEqual(auth.captchaToken, 'CTOK')
  } finally {
    global.fetch = origFetch
  }
})

test('captcha-required login initializes captcha and replays the password request once', async () => {
  const auth = makeAuth()
  const client = new PikPakClient(auth)
  const origFetch = global.fetch
  let loginAttempts = 0
  const fetchMock = makeFetch({
    'POST /v1/auth/signin': () => {
      loginAttempts += 1
      if (loginAttempts === 1) {
        return { status: 401, body: JSON.stringify({ error_code: 'captcha_required' }) }
      }
      return {
        status: 200,
        body: JSON.stringify({
          access_token: 'login-access',
          refresh_token: 'login-refresh',
          expires_in: 3600,
          refresh_token_expires_in: 7200,
        }),
      }
    },
    'POST /v1/shield/captcha/init': {
      status: 200,
      body: JSON.stringify({ captcha_token: 'login-captcha', expires_in: 300 }),
    },
  })
  global.fetch = fetchMock
  try {
    const result = await client.login('u', 'p')
    assert.strictEqual(result.access_token, 'login-access')
    assert.strictEqual(loginAttempts, 2)
    assert.strictEqual(fetchMock.calls[2].headers['x-captcha-token'], 'login-captcha')
    const loginBody = JSON.parse(fetchMock.calls[0].body)
    assert.deepStrictEqual(loginBody, { client_id: 'YvtoWO6GNHiuCl7x', username: 'u', password: 'p' })
    const captchaBody = JSON.parse(fetchMock.calls[1].body)
    assert.strictEqual(captchaBody.action, 'POST:/v1/auth/signin')
    assert.strictEqual(captchaBody.meta.username, 'u')
  } finally {
    global.fetch = origFetch
  }
})

test('listFiles forwards its AbortSignal to the API transport', async () => {
  const auth = makeAuth()
  const controller = new AbortController()
  let descriptor
  const client = new PikPakClient(auth, null, {
    transport: {
      async request(value) {
        descriptor = value
        return JSON.stringify({ files: [], next_page_token: '' })
      },
    },
  })

  await client.listFiles('root', 'next', { signal: controller.signal })
  assert.strictEqual(descriptor.signal, controller.signal)
})

test('listFiles forwards sort options together with the existing abort options', async () => {
  const auth = makeAuth()
  const controller = new AbortController()
  let descriptor
  const client = new PikPakClient(auth, null, {
    transport: {
      async request(value) {
        descriptor = value
        return JSON.stringify({ files: [], next_page_token: '' })
      },
    },
  })

  await client.listFiles('root', 'next', {
    sort: 'size',
    sort_direction: 'asc',
    signal: controller.signal,
    expectedAuthEpoch: 7,
  })
  const query = new URL(descriptor.url).searchParams
  assert.strictEqual(query.get('sort'), 'size')
  assert.strictEqual(query.get('sort_direction'), 'asc')
  assert.strictEqual(descriptor.signal, controller.signal)
  assert.strictEqual(descriptor.expectedAuthEpoch, 7)
})

test('password login rejects only empty account or password before network', async () => {
  const auth = makeAuth()
  const client = new PikPakClient(auth)
  const origFetch = global.fetch
  let calls = 0
  global.fetch = async () => { calls += 1; throw new Error('must not fetch') }
  try {
    await assert.rejects(client.login('   ', 'password'), error => error.code === 'login_account_empty')
    await assert.rejects(client.login('plain-user', ''), error => error.code === 'login_password_empty')
    assert.strictEqual(calls, 0)
  } finally {
    global.fetch = origFetch
  }
})

test('startGoogleLogin fetches a provider uri with Google state', async () => {
  const auth = makeAuth()
  const client = new PikPakClient(auth)
  const origFetch = global.fetch
  const fetchMock = makeFetch({
    'GET /v1/auth/provider/uri': { status: 200, body: JSON.stringify({ uri: 'https://accounts.google.com/o/oauth2/auth?x=1' }) },
  })
  global.fetch = fetchMock
  try {
    const r = await client.startGoogleLogin()
    assert.strictEqual(r.uri, 'https://accounts.google.com/o/oauth2/auth?x=1')
    assert.strictEqual(r.redirectUri, 'https://local.mypikpak.com/auth')
    const url = new URL(fetchMock.calls[0].url)
    assert.strictEqual(url.searchParams.get('provider_id'), 'google.com')
    assert.strictEqual(url.searchParams.get('redirect_uri'), 'https://local.mypikpak.com/auth')
    const state = oauth.parseProviderStatePayload(url.searchParams.get('state'))
    assert.match(state.state, /^[0-9a-f]{32}$/)
    assert.strictEqual(state.redirectUri, 'https://local.mypikpak.com/auth')
  } finally {
    global.fetch = origFetch
  }
})

test('completeGoogleLogin accepts direct provider/token access tokens', async () => {
  const auth = makeAuth()
  const client = new PikPakClient(auth)
  const origFetch = global.fetch
  const fetchMock = makeFetch({
    'GET /v1/auth/provider/uri': { status: 200, body: JSON.stringify({ uri: 'https://accounts.google.com/o/oauth2/auth?x=1' }) },
    'POST /v1/auth/provider/token': {
      status: 200,
      body: JSON.stringify({
        access_token: 'oauth-access',
        refresh_token: 'oauth-refresh',
        expires_in: 3600,
        refresh_token_expires_in: 7200,
      }),
    },
  })
  global.fetch = fetchMock
  try {
    await client.startGoogleLogin()
    const state = new URL(fetchMock.calls[0].url).searchParams.get('state')
    const r = await client.completeGoogleLogin(`https://local.mypikpak.com/auth?code=provider-code&state=${state}`)
    assert.deepStrictEqual(r, { signedIn: true })
    assert.strictEqual(auth.tokens.access, 'oauth-access')
    assert.strictEqual(auth.tokens.refresh, 'oauth-refresh')
    const body = JSON.parse(fetchMock.calls[1].body)
    assert.strictEqual(body.provider_code, 'provider-code')
  } finally {
    global.fetch = origFetch
  }
})

test('completeGoogleLogin exchanges provider_token when provider/token is indirect', async () => {
  const auth = makeAuth()
  const client = new PikPakClient(auth)
  const origFetch = global.fetch
  const fetchMock = makeFetch({
    'GET /v1/auth/provider/uri': { status: 200, body: JSON.stringify({ uri: 'https://accounts.google.com/o/oauth2/auth?x=1' }) },
    'POST /v1/auth/provider/token': {
      status: 200,
      body: JSON.stringify({ provider_token: 'provider-token-secret' }),
    },
    'POST /v1/auth/signin/with/provider': {
      status: 200,
      body: JSON.stringify({
        access_token: 'final-access',
        refresh_token: 'final-refresh',
        expires_in: 3600,
        refresh_token_expires_in: 7200,
      }),
    },
  })
  global.fetch = fetchMock
  try {
    await client.startGoogleLogin()
    const state = new URL(fetchMock.calls[0].url).searchParams.get('state')
    const r = await client.completeGoogleLogin(`https://local.mypikpak.com/auth?code=provider-code&state=${state}`)
    assert.deepStrictEqual(r, { signedIn: true })
    assert.strictEqual(auth.tokens.access, 'final-access')
    assert.strictEqual(auth.tokens.refresh, 'final-refresh')
    assert.strictEqual(fetchMock.calls[2].path, '/v1/auth/signin/with/provider')
    assert.strictEqual(JSON.parse(fetchMock.calls[2].body).provider_token, 'provider-token-secret')
  } finally {
    global.fetch = origFetch
  }
})


test('startProviderLogin maps the Apple method key to its fixed profile', async () => {
  const auth = makeAuth()
  const client = new PikPakClient(auth)
  const origFetch = global.fetch
  const fetchMock = makeFetch({
    'GET /v1/auth/provider/uri': { status: 200, body: JSON.stringify({ uri: 'https://appleid.apple.com/auth/authorize?x=1' }) },
  })
  global.fetch = fetchMock
  try {
    const r = await client.startProviderLogin('apple')
    assert.strictEqual(r.uri, 'https://appleid.apple.com/auth/authorize?x=1')
    assert.strictEqual(r.title, 'Apple Login')
    const url = new URL(fetchMock.calls[0].url)
    assert.strictEqual(url.searchParams.get('provider_id'), 'apple.com')
  } finally {
    global.fetch = origFetch
  }
})

test('startProviderLogin maps the Facebook method key to its fixed profile', async () => {
  const auth = makeAuth()
  const client = new PikPakClient(auth)
  const origFetch = global.fetch
  const fetchMock = makeFetch({
    'GET /v1/auth/provider/uri': { status: 200, body: JSON.stringify({ uri: 'https://www.facebook.com/dialog/oauth?x=1' }) },
  })
  global.fetch = fetchMock
  try {
    const r = await client.startProviderLogin('facebook')
    assert.strictEqual(r.uri, 'https://www.facebook.com/dialog/oauth?x=1')
    const url = new URL(fetchMock.calls[0].url)
    assert.strictEqual(url.searchParams.get('provider_id'), 'facebook.v2.com')
  } finally {
    global.fetch = origFetch
  }
})

test('QR login starts with a device code and verification URL', async () => {
  const auth = makeAuth()
  const client = new PikPakClient(auth)
  const origFetch = global.fetch
  const fetchMock = makeFetch({
    'POST /v1/auth/device/code': {
      status: 200,
      body: JSON.stringify({
        device_code: 'device-secret',
        user_code: 'USER-CODE',
        expires_in: 300,
        interval: 2,
        verification_url: 'https://mypikpak.com/drive/qr-login',
        verification_uri_complete: 'https://mypikpak.com/drive/qr-login?user_code=USER-CODE',
        short_uri_complete: 'https://mypikpak.com/s/short-code',
      }),
    },
  })
  global.fetch = fetchMock
  try {
    const r = await client.startQrLogin()
    assert.strictEqual(r.deviceCode, 'device-secret')
    assert.strictEqual(r.userCode, 'USER-CODE')
    assert.strictEqual(r.interval, 2)
    assert.strictEqual(r.verificationUriComplete, 'https://mypikpak.com/drive/qr-login?user_code=USER-CODE')
    assert.strictEqual(r.shortUriComplete, 'https://mypikpak.com/s/short-code')
    assert.strictEqual(fetchMock.calls[0].headers.Authorization, undefined)
  } finally {
    global.fetch = origFetch
  }
})

test('QR login polling returns pending until the device token is authorized', async () => {
  const auth = makeAuth()
  const client = new PikPakClient(auth)
  const origFetch = global.fetch
  let attempt = 0
  const fetchMock = makeFetch({
    'POST /v1/auth/token': (body) => {
      const parsed = JSON.parse(body)
      assert.strictEqual(parsed.grant_type, 'urn:ietf:params:oauth:grant-type:device_code')
      assert.strictEqual(parsed.device_code, 'device-secret')
      attempt++
      if (attempt === 1) {
        return { status: 400, body: JSON.stringify({ error: 'authorization_pending', error_code: 4050 }) }
      }
      return {
        status: 200,
        body: JSON.stringify({
          access_token: 'qr-access',
          refresh_token: 'qr-refresh',
          expires_in: 3600,
          refresh_token_expires_in: 7200,
        }),
      }
    },
  })
  global.fetch = fetchMock
  try {
    assert.deepStrictEqual(await client.pollQrLogin('device-secret'), {
      signedIn: false,
      pending: true,
      reason: 'authorization_pending',
    })
    assert.deepStrictEqual(await client.pollQrLogin('device-secret'), {
      signedIn: true,
      pending: false,
    })
    assert.strictEqual(auth.tokens.access, 'qr-access')
    assert.strictEqual(auth.tokens.refresh, 'qr-refresh')
    assert.strictEqual(fetchMock.calls[0].headers.Authorization, undefined)
    assert.strictEqual(fetchMock.calls[1].headers.Authorization, undefined)
  } finally {
    global.fetch = origFetch
  }
})

test('completeProviderLogin exchanges Apple provider_token end to end', async () => {
  const auth = makeAuth()
  const client = new PikPakClient(auth)
  const origFetch = global.fetch
  const fetchMock = makeFetch({
    'GET /v1/auth/provider/uri': { status: 200, body: JSON.stringify({ uri: 'https://appleid.apple.com/auth/authorize?x=1' }) },
    'POST /v1/auth/provider/token': {
      status: 200,
      body: JSON.stringify({ provider_token: 'apple-provider-token' }),
    },
    'POST /v1/auth/signin/with/provider': {
      status: 200,
      body: JSON.stringify({
        access_token: 'apple-access',
        refresh_token: 'apple-refresh',
        expires_in: 3600,
        refresh_token_expires_in: 7200,
      }),
    },
  })
  global.fetch = fetchMock
  try {
    await client.startProviderLogin('apple')
    const state = new URL(fetchMock.calls[0].url).searchParams.get('state')
    const r = await client.completeProviderLogin(`https://local.mypikpak.com/auth?code=apple-code&id_token=apple-id-token&state=${state}`)
    assert.deepStrictEqual(r, { signedIn: true })
    assert.strictEqual(auth.tokens.access, 'apple-access')
    // Apple exchanges its id token and does not submit the authorization code.
    assert.strictEqual(JSON.parse(fetchMock.calls[1].body).provider_id, 'apple.com')
    assert.strictEqual(JSON.parse(fetchMock.calls[1].body).provider_id_token, 'apple-id-token')
    assert.ok(!('provider_code' in JSON.parse(fetchMock.calls[1].body)))
  } finally {
    global.fetch = origFetch
  }
})

test('startProviderLogin rejects raw or unknown provider ids before network', async () => {
  const auth = makeAuth()
  const client = new PikPakClient(auth)
  const origFetch = global.fetch
  let calls = 0
  global.fetch = async () => { calls += 1; throw new Error('must not fetch') }
  try {
    await assert.rejects(client.startProviderLogin('apple.com'), error => error.code === 'oauth_provider_unsupported')
    await assert.rejects(client.startProviderLogin('unknown'), error => error.code === 'oauth_provider_unsupported')
    assert.strictEqual(calls, 0)
  } finally {
    global.fetch = origFetch
  }
})

test('provider cancellation or malformed Apple callback never starts token exchange', async () => {
  const auth = makeAuth()
  const client = new PikPakClient(auth)
  const origFetch = global.fetch
  const fetchMock = makeFetch({
    'GET /v1/auth/provider/uri': {
      status: 200,
      body: JSON.stringify({ uri: 'https://provider.example/authorize' }),
    },
  })
  global.fetch = fetchMock
  try {
    const facebook = await client.startProviderLogin('facebook')
    const facebookState = new URL(fetchMock.calls[0].url).searchParams.get('state')
    await assert.rejects(
      client.completeProviderLogin(
        `https://local.mypikpak.com/auth?error=access_denied&error_reason=user_denied&state=${facebookState}`,
        facebook.attemptId
      ),
      error => error.code === 'oauth_cancelled'
    )

    const apple = await client.startProviderLogin('apple')
    const appleState = new URL(fetchMock.calls[1].url).searchParams.get('state')
    await assert.rejects(
      client.completeProviderLogin(
        `https://local.mypikpak.com/auth?code=apple-code&state=${appleState}`,
        apple.attemptId
      ),
      error => error.code === 'oauth_invalid_response'
    )
    assert.strictEqual(fetchMock.calls.length, 2)
  } finally {
    global.fetch = origFetch
  }
})

test('parallel provider attempts keep independent provider ids and CSRF states', async () => {
  const auth = makeAuth()
  const client = new PikPakClient(auth)
  const origFetch = global.fetch
  const exchanges = []
  const fetchMock = makeFetch({
    'GET /v1/auth/provider/uri': {
      status: 200,
      body: JSON.stringify({ uri: 'https://provider.example/authorize' }),
    },
    'POST /v1/auth/provider/token': (body) => {
      const request = JSON.parse(body)
      exchanges.push(request)
      const exchangeValue = request.provider_id_token || request.provider_code
      return {
        status: 200,
        body: JSON.stringify({
          access_token: `access-${exchangeValue}`,
          refresh_token: `refresh-${exchangeValue}`,
          expires_in: 3600,
          refresh_token_expires_in: 7200,
        }),
      }
    },
  })
  global.fetch = fetchMock
  try {
    const google = await client.startProviderLogin('google')
    const apple = await client.startProviderLogin('apple')
    const googleState = new URL(fetchMock.calls[0].url).searchParams.get('state')
    const appleState = new URL(fetchMock.calls[1].url).searchParams.get('state')

    await assert.rejects(
      client.completeProviderLogin(
        `https://local.mypikpak.com/auth?code=wrong&state=${googleState}`,
        apple.attemptId
      ),
      error => error.code === 'oauth_state_mismatch'
    )
    await client.completeProviderLogin(
      `https://local.mypikpak.com/auth?code=apple-code&id_token=apple-id-token&state=${appleState}`,
      apple.attemptId
    )
    await assert.rejects(
      client.completeProviderLogin(
        `https://local.mypikpak.com/auth?code=google-code&state=${googleState}`,
        google.attemptId
      ),
      error => error.code === 'oauth_attempt_missing'
    )

    const replacementGoogle = await client.startProviderLogin('google')
    const replacementGoogleState = new URL(fetchMock.calls[3].url).searchParams.get('state')
    await client.completeProviderLogin(
      `https://local.mypikpak.com/auth?code=google-code&state=${replacementGoogleState}`,
      replacementGoogle.attemptId
    )

    assert.deepStrictEqual(exchanges.map(item => [item.provider_id, item.provider_id_token || item.provider_code]), [
      ['apple.com', 'apple-id-token'],
      ['google.com', 'google-code'],
    ])
    assert.notStrictEqual(google.attemptId, apple.attemptId)
  } finally {
    global.fetch = origFetch
  }
})

test('logout prevents a late password response from restoring the session', async () => {
  const auth = makeAuth()
  let release
  const gate = new Promise(resolve => { release = resolve })
  const client = new PikPakClient(auth, null, {
    fetch: async () => {
      await gate
      return {
        ok: true,
        status: 200,
        text: async () => JSON.stringify({
          access_token: 'late-password-access',
          refresh_token: 'late-password-refresh',
          expires_in: 3600,
          refresh_token_expires_in: 7200,
        }),
      }
    },
  })

  const login = client.login('user@example.com', 'password')
  auth.logout()
  release()

  await assert.rejects(login, error => error.code === 'auth_session_changed')
  assert.strictEqual(auth.tokens, null)
})

test('logout prevents late QR and provider exchanges from restoring the session', async () => {
  for (const flow of ['qr', 'provider']) {
    const auth = makeAuth()
    let release
    let providerState = ''
    const gate = new Promise(resolve => { release = resolve })
    const client = new PikPakClient(auth, null, {
      fetch: async (value) => {
        const url = new URL(value)
        if (url.pathname === '/v1/auth/provider/uri') {
          providerState = url.searchParams.get('state')
          return {
            ok: true,
            status: 200,
            text: async () => JSON.stringify({ uri: 'https://provider.example/authorize' }),
          }
        }
        await gate
        return {
          ok: true,
          status: 200,
          text: async () => JSON.stringify({
            access_token: `late-${flow}-access`,
            refresh_token: `late-${flow}-refresh`,
            expires_in: 3600,
            refresh_token_expires_in: 7200,
          }),
        }
      },
    })

    let completion
    if (flow === 'qr') {
      const epoch = auth.authEpoch
      completion = client.pollQrLogin('device-code', epoch)
    } else {
      const started = await client.startProviderLogin('google')
      completion = client.completeProviderLogin(
        `https://local.mypikpak.com/auth?code=provider-code&state=${providerState}`,
        started.attemptId
      )
    }
    auth.logout()
    release()

    await assert.rejects(completion, error => error.code === 'auth_session_changed')
    assert.strictEqual(auth.tokens, null)
  }
})

test('createFolder posts the epoch-bound mkdir mutation and returns the created id', async () => {
  const auth = makeAuth()
  const client = new PikPakClient(auth)
  const origFetch = global.fetch
  const fetchMock = makeFetch({
    'POST /drive/v1/files': { status: 200, body: JSON.stringify({ file: { id: 'newfolder' } }) },
  })
  global.fetch = fetchMock
  try {
    const r = await client.createFolder('Sub', 'root', { expectedAuthEpoch: auth.authEpoch })
    assert.deepStrictEqual(r, { operation: 'mkdir', id: 'newfolder', parentId: 'root' })
    assert.strictEqual(JSON.parse(fetchMock.calls[0].body).name, 'Sub')
  } finally {
    global.fetch = origFetch
  }
})

test('captchaActionForMutation is METHOD:path', () => {
  assert.strictEqual(
    captchaActionForMutation({ method: 'POST', url: 'https://api-drive.mypikpak.com/drive/v1/files' }),
    'POST:/drive/v1/files'
  )
})

test('shareGet parses the shared file list response', async () => {
  const auth = makeAuth()
  const client = new PikPakClient(auth)
  const origFetch = global.fetch
  const fetchMock = makeFetch({
    'GET /drive/v1/share': {
      status: 200,
      body: JSON.stringify({
        files: [
          { id: 'shared-file-1', name: 'Shared Movie.mkv', kind: 'drive#file', size: '42' },
        ],
        next_page_token: '',
      }),
    },
  })
  global.fetch = fetchMock
  try {
    const r = await client.shareGet('share-123', '2468', 'next-page')
    assert.strictEqual(r.ok, true)
    assert.strictEqual(r.files.length, 1)
    assert.strictEqual(r.files[0].id, 'shared-file-1')
    const url = new URL(fetchMock.calls[0].url)
    assert.strictEqual(url.searchParams.get('share_id'), 'share-123')
    assert.strictEqual(url.searchParams.get('pass_code'), '2468')
    assert.strictEqual(url.searchParams.get('page_token'), 'next-page')
  } finally {
    global.fetch = origFetch
  }
})

test('shareList traverses the owned-share endpoint with stable de-duplication', async () => {
  const auth = makeAuth()
  const client = new PikPakClient(auth)
  const origFetch = global.fetch
  let page = 0
  const fetchMock = makeFetch({
    'GET /drive/v1/share/list': () => ++page === 1
      ? { status: 200, body: JSON.stringify({ share_list: [{ share_id: 's1', share_text: 'One' }], next_page_token: 'p2' }) }
      : { status: 200, body: JSON.stringify({ share_list: [{ share_id: 's1', share_text: 'Duplicate' }, { share_id: 's2', share_text: 'Two' }] }) },
  })
  global.fetch = fetchMock
  try {
    const r = await client.shareList()
    assert.strictEqual(r.ok, true)
    assert.strictEqual(r.shares.length, 2)
    assert.strictEqual(r.shares[0].id, 's1')
    assert.strictEqual(r.shares[0].title, 'One')
    assert.strictEqual(r.shares[1].id, 's2')
    assert.strictEqual(fetchMock.calls.length, 2)
    assert.strictEqual(new URL(fetchMock.calls[0].url).pathname, '/drive/v1/share/list')
    assert.strictEqual(new URL(fetchMock.calls[0].url).searchParams.get('thumbnail_size'), 'SIZE_SMALL')
    assert.strictEqual(new URL(fetchMock.calls[1].url).searchParams.get('page_token'), 'p2')
  } finally {
    global.fetch = origFetch
  }
})

test('createFolder rejects malformed provider ids with a stable code', async () => {
  const client = new PikPakClient(makeAuth(), null, {
    transport: { request: async () => '{"file":{"id":""}}' },
  })
  await assert.rejects(
    client.createFolder('Sub', 'root'),
    error => error.code === 'mkdir_response_malformed' && !/\{|file/i.test(error.message)
  )
})

test('offline create uses the exact destination contract and returns only identifiers', async () => {
  const descriptors = []
  const client = new PikPakClient(makeAuth(), null, {
    transport: {
      request: async (descriptor) => {
        descriptors.push(descriptor)
        return JSON.stringify({
          task: { id: 'task-1', source_url: 'https://secret.example/source' },
          file: { id: 'file-1', web_content_link: 'https://secret.example/file' },
        })
      },
    },
  })
  const result = await client.offlineAdd('https://example.test/source', 'folder-1', { expectedAuthEpoch: 4 })
  assert.deepStrictEqual(result, { taskId: 'task-1', fileId: 'file-1' })
  assert.doesNotMatch(JSON.stringify(result), /secret\.example|example\.test/)
  assert.strictEqual(descriptors[0].expectedAuthEpoch, 4)
  assert.deepStrictEqual(JSON.parse(descriptors[0].body), {
    kind: 'drive#file',
    upload_type: 'UPLOAD_TYPE_URL',
    url: { url: 'https://example.test/source' },
    params: { from: 'manual', with_thumbnail: 'true' },
    parent_id: 'folder-1',
  })
})

test('task listing traverses active then completed pages and active records win de-duplication', async () => {
  const calls = []
  const auth = makeAuth()
  const client = new PikPakClient(auth, null, {
    transport: {
      request: async (descriptor) => {
        const url = new URL(descriptor.url)
        const filters = JSON.parse(url.searchParams.get('filters'))
        const phases = filters.phase.in.split(',')
        const token = url.searchParams.get('page_token') || ''
        calls.push({ phases, token, url })
        assert.strictEqual(descriptor.expectedAuthEpoch, auth.authEpoch)
        if (phases.includes('PHASE_TYPE_RUNNING')) {
          if (!token) return JSON.stringify({ tasks: [{ id: 'a', name: 'active-a' }], next_page_token: 'active-2' })
          return JSON.stringify({ tasks: [{ id: 'b', name: 'active-b' }] })
        }
        return JSON.stringify({ tasks: [{ id: 'a', name: 'completed-a' }, { id: 'c', name: 'completed-c' }] })
      },
    },
  })

  const result = await client.listTasks()
  assert.deepStrictEqual(result.tasks.map((task) => task.name), ['active-a', 'active-b', 'completed-c'])
  assert.deepStrictEqual(calls.map((call) => call.phases), [
    ACTIVE_TASK_PHASES,
    ACTIVE_TASK_PHASES,
    COMPLETED_TASK_PHASES,
  ])
  assert.deepStrictEqual(calls.map((call) => call.token), ['', 'active-2', ''])
  assert.ok(calls.every((call) => call.url.searchParams.get('thumbnail_size') === 'SIZE_SMALL'))
  assert.ok(calls.every((call) => call.url.searchParams.get('with') === 'reference_resource'))
})

test('active task listing reuses the bounded active phase pass without reading completed history', async () => {
  const calls = []
  const auth = makeAuth()
  const client = new PikPakClient(auth, null, {
    transport: {
      request: async (descriptor) => {
        const url = new URL(descriptor.url)
        const phases = JSON.parse(url.searchParams.get('filters')).phase.in.split(',')
        calls.push({ phases, epoch: descriptor.expectedAuthEpoch })
        return JSON.stringify({
          tasks: [{
            id: 'active-1',
            phase: 'PHASE_TYPE_RUNNING',
            source_url: 'https://secret.example/source',
            reference_resource: { name: 'Active item' },
          }],
        })
      },
    },
  })

  const result = await client.listActiveTasks()

  assert.deepStrictEqual(result.tasks.map((task) => task.id), ['active-1'])
  assert.deepStrictEqual(calls, [{ phases: ACTIVE_TASK_PHASES, epoch: auth.authEpoch }])
  assert.doesNotMatch(JSON.stringify(result), /secret\.example/)
})

test('task listing rejects repeated page tokens and malformed pages', async () => {
  const cyclic = new PikPakClient(makeAuth(), null, {
    transport: { request: async () => JSON.stringify({ tasks: [], next_page_token: 'same' }) },
  })
  await assert.rejects(cyclic.listTasks(), error => error.code === 'offline_task_list_cycle')

  const malformed = new PikPakClient(makeAuth(), null, {
    transport: { request: async () => JSON.stringify({ data: {} }) },
  })
  await assert.rejects(malformed.listTasks(), error => error.code === 'offline_task_list_malformed')
})

test('clearTasks lists only completed work and deletes in chunks of at most 50', async () => {
  const deleteCalls = []
  const tasks = Array.from({ length: 51 }, (_, index) => ({
    id: `task-${index + 1}`,
    phase: 'PHASE_TYPE_COMPLETE',
  }))
  tasks.push({ id: 'active-must-survive', phase: 'PHASE_TYPE_RUNNING' })
  const auth = makeAuth()
  const client = new PikPakClient(auth, null, {
    transport: {
      request: async (descriptor) => {
        assert.strictEqual(descriptor.expectedAuthEpoch, auth.authEpoch)
        if (descriptor.method === 'GET') {
          const phases = JSON.parse(new URL(descriptor.url).searchParams.get('filters')).phase.in.split(',')
          assert.deepStrictEqual(phases, COMPLETED_TASK_PHASES)
          return JSON.stringify({ tasks })
        }
        const url = new URL(descriptor.url)
        assert.strictEqual(url.searchParams.get('delete_files'), 'false')
        deleteCalls.push(url.searchParams.getAll('task_ids'))
        return '{}'
      },
    },
  })
  assert.deepStrictEqual(await client.clearTasks(), { deleted: 51, chunks: 2 })
  assert.deepStrictEqual(deleteCalls.map((ids) => ids.length), [50, 1])
  assert.ok(deleteCalls.flat().every((id) => id !== 'active-must-survive'))
})

test('deleteTask binds its mutation to the initiating auth epoch', async () => {
  const auth = makeAuth()
  let descriptor = null
  const client = new PikPakClient(auth, null, {
    transport: { request: async (value) => { descriptor = value; return '{}' } },
  })
  assert.deepStrictEqual(await client.deleteTask('task-1'), { deleted: 1 })
  assert.strictEqual(descriptor.expectedAuthEpoch, auth.authEpoch)
})

test('clearTasks is a successful no-op when no completed work exists', async () => {
  let mutations = 0
  const client = new PikPakClient(makeAuth(), null, {
    transport: {
      request: async (descriptor) => {
        if (descriptor.method !== 'GET') mutations += 1
        return JSON.stringify({ tasks: [] })
      },
    },
  })
  assert.deepStrictEqual(await client.clearTasks(), { deleted: 0, chunks: 0 })
  assert.strictEqual(mutations, 0)
})

test('shareList traverses the current top-level data array envelope', async () => {
  const client = new PikPakClient(makeAuth())
  const origFetch = global.fetch
  let page = 0
  const fetchMock = makeFetch({
    'GET /drive/v1/share/list': () => ++page === 1
      ? { status: 200, body: JSON.stringify({ data: [{ share_id: 'current-1', title: 'Current' }], next_page_token: 'p2' }) }
      : { status: 200, body: JSON.stringify({ data: [{ share_id: 'current-2', title: 'Second' }], next_page_token: '' }) },
  })
  global.fetch = fetchMock
  try {
    const result = await client.shareList()
    assert.deepStrictEqual(result.shares.map((share) => share.id), ['current-1', 'current-2'])
    assert.strictEqual(fetchMock.calls.length, 2)
    assert.strictEqual(new URL(fetchMock.calls[1].url).searchParams.get('page_token'), 'p2')
  } finally {
    global.fetch = origFetch
  }
})

test('shareList falls back to the legacy endpoint only when the new endpoint is unavailable', async () => {
  const client = new PikPakClient(makeAuth())
  const origFetch = global.fetch
  const fetchMock = makeFetch({
    'GET /drive/v1/share/list': { status: 404, body: JSON.stringify({ error: 'not found' }) },
    'GET /drive/v1/share': { status: 200, body: JSON.stringify({ share_list: [{ share_id: 'legacy-1' }] }) },
  })
  global.fetch = fetchMock
  try {
    const r = await client.shareList()
    assert.strictEqual(r.shares[0].id, 'legacy-1')
    assert.deepStrictEqual(fetchMock.calls.map((call) => call.path), ['/drive/v1/share/list', '/drive/v1/share'])
  } finally {
    global.fetch = origFetch
  }
})

test('shareList does not hide a request-shape 400 behind a legacy fallback', async () => {
  const client = new PikPakClient(makeAuth())
  const origFetch = global.fetch
  const fetchMock = makeFetch({
    'GET /drive/v1/share/list': { status: 400, body: JSON.stringify({ error: '请求参数错误' }) },
  })
  global.fetch = fetchMock
  try {
    await assert.rejects(() => client.shareList(), (error) => error && error.status === 400)
    assert.strictEqual(fetchMock.calls.length, 1)
  } finally {
    global.fetch = origFetch
  }
})

test('shareList rejects a repeated page token instead of looping', async () => {
  const client = new PikPakClient(makeAuth())
  const origFetch = global.fetch
  const fetchMock = makeFetch({
    'GET /drive/v1/share/list': { status: 200, body: JSON.stringify({ share_list: [], next_page_token: 'same' }) },
  })
  global.fetch = fetchMock
  try {
    await assert.rejects(() => client.shareList(), (error) => error && error.code === 'share_list_page_cycle')
    assert.strictEqual(fetchMock.calls.length, 2)
  } finally {
    global.fetch = origFetch
  }
})

test('shareList rejects a malformed owned-share payload', async () => {
  const client = new PikPakClient(makeAuth())
  const origFetch = global.fetch
  const fetchMock = makeFetch({
    'GET /drive/v1/share/list': { status: 200, body: JSON.stringify({ unexpected: [] }) },
  })
  global.fetch = fetchMock
  try {
    await assert.rejects(() => client.shareList(), (error) => error && error.code === 'share_list_malformed')
  } finally {
    global.fetch = origFetch
  }
})

test('shareList stops after the bounded page limit', async () => {
  const client = new PikPakClient(makeAuth())
  const origFetch = global.fetch
  let calls = 0
  const fetchMock = makeFetch({
    'GET /drive/v1/share/list': () => ({
      status: 200,
      body: JSON.stringify({ share_list: [], next_page_token: `page-${++calls}` }),
    }),
  })
  global.fetch = fetchMock
  try {
    await assert.rejects(() => client.shareList(), (error) => error && error.code === 'share_list_page_limit')
    assert.strictEqual(fetchMock.calls.length, 100)
  } finally {
    global.fetch = origFetch
  }
})

test('loadAccountInfo combines user profile, quota, and VIP info', async () => {
  const auth = makeAuth()
  const client = new PikPakClient(auth)
  const origFetch = global.fetch
  const fetchMock = makeFetch({
    'GET /v1/user/me': {
      status: 200,
      body: JSON.stringify({
        sub: 'user-1',
        name: 'Sample User',
        email: 'sample.user@example.com',
        picture: 'https://avatar.example/user-1.png',
      }),
    },
    'GET /drive/v1/about': {
      status: 200,
      body: JSON.stringify({ quota: { usage: '1024', limit: '4096' } }),
    },
    'GET /drive/v1/privilege/vip': {
      status: 200,
      body: JSON.stringify({ data: { status: 'ok', type: 'platinum', expire: '2026-12-31T00:00:00Z' } }),
    },
  })
  global.fetch = fetchMock
  try {
    const r = await client.loadAccountInfo()
    assert.strictEqual(r.id, 'user-1')
    assert.strictEqual(r.name, 'Sample User')
    assert.strictEqual(r.email, 'sample.user@example.com')
    assert.strictEqual(r.avatarUrl, 'https://avatar.example/user-1.png')
    assert.strictEqual(r.used, 1024)
    assert.strictEqual(r.total, 4096)
    assert.strictEqual(r.vipActive, true)
    assert.strictEqual(r.vipType, 'platinum')
    assert.strictEqual(r.vipExpiresAt, '2026-12-31T00:00:00Z')
    assert.strictEqual(r.partial, false)
  } finally {
    global.fetch = origFetch
  }
})

test('getMedias resolves the preferredUrl from a medias response', async () => {
  const auth = makeAuth()
  const client = new PikPakClient(auth)
  const origFetch = global.fetch
  global.fetch = makeFetch({
    'GET /drive/v1/files/f1/medias': {
      status: 200,
      body: JSON.stringify({ medias: [{ category: 'original', transcode: 'none', quality: 'Original', link: { url: 'https://cdn.example/o.mp4' } }] }),
    },
  })
  try {
    const m = await client.getMedias('f1')
    assert.strictEqual(m.preferredUrl, 'https://cdn.example/o.mp4')
    assert.strictEqual(m.renditions[0].quality, 'Original')
  } finally {
    global.fetch = origFetch
  }
})
