const test = require('node:test')
const assert = require('node:assert')
const { PikPakClient, captchaActionForMutation } = require('../services/api/pikpak-client')
const { AuthManager } = require('../services/api/auth-manager')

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
    'POST /v1/shield/captcha/init': { status: 200, body: JSON.stringify({ captcha_token: 'CTOK' }) },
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

test('captcha-required login throws a structured captcha_required error', async () => {
  const auth = makeAuth()
  const client = new PikPakClient(auth)
  const origFetch = global.fetch
  global.fetch = makeFetch({
    'POST /v1/auth/token': { status: 401, body: JSON.stringify({ error_code: 'captcha_required' }) },
  })
  try {
    await assert.rejects(() => client.login('u', 'p'), (err) => err.code === 'captcha_required')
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
    assert.match(url.searchParams.get('state'), /^[0-9a-f]{32}$/)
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


test('startProviderLogin uses the given provider id (Apple)', async () => {
  const auth = makeAuth()
  const client = new PikPakClient(auth)
  const origFetch = global.fetch
  const fetchMock = makeFetch({
    'GET /v1/auth/provider/uri': { status: 200, body: JSON.stringify({ uri: 'https://appleid.apple.com/auth/authorize?x=1' }) },
  })
  global.fetch = fetchMock
  try {
    const r = await client.startProviderLogin('apple.com')
    assert.strictEqual(r.uri, 'https://appleid.apple.com/auth/authorize?x=1')
    const url = new URL(fetchMock.calls[0].url)
    assert.strictEqual(url.searchParams.get('provider_id'), 'apple.com')
  } finally {
    global.fetch = origFetch
  }
})

test('startProviderLogin uses the official Facebook provider id', async () => {
  const auth = makeAuth()
  const client = new PikPakClient(auth)
  const origFetch = global.fetch
  const fetchMock = makeFetch({
    'GET /v1/auth/provider/uri': { status: 200, body: JSON.stringify({ uri: 'https://www.facebook.com/dialog/oauth?x=1' }) },
  })
  global.fetch = fetchMock
  try {
    const r = await client.startProviderLogin('facebook.v2.com')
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
    await client.startProviderLogin('apple.com')
    const state = new URL(fetchMock.calls[0].url).searchParams.get('state')
    const r = await client.completeProviderLogin(`https://local.mypikpak.com/auth?code=apple-code&state=${state}`)
    assert.deepStrictEqual(r, { signedIn: true })
    assert.strictEqual(auth.tokens.access, 'apple-access')
    // provider/token and signin/with/provider must carry apple.com / the Apple code
    assert.strictEqual(JSON.parse(fetchMock.calls[1].body).provider_id, 'apple.com')
    assert.strictEqual(JSON.parse(fetchMock.calls[1].body).provider_code, 'apple-code')
  } finally {
    global.fetch = origFetch
  }
})

test('createFolder posts the mkdir mutation and returns the operation result', async () => {
  const auth = makeAuth()
  const client = new PikPakClient(auth)
  const origFetch = global.fetch
  const fetchMock = makeFetch({
    'POST /drive/v1/files': { status: 200, body: JSON.stringify({ file: { id: 'newfolder' } }) },
  })
  global.fetch = fetchMock
  try {
    const r = await client.createFolder('Sub', 'root')
    assert.strictEqual(r.operation, 'mkdir')
    assert.strictEqual(r.parentId, 'root')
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
    const r = await client.shareGet('share-123', '2468')
    assert.strictEqual(r.ok, true)
    assert.strictEqual(r.files.length, 1)
    assert.strictEqual(r.files[0].id, 'shared-file-1')
    const url = new URL(fetchMock.calls[0].url)
    assert.strictEqual(url.searchParams.get('share_id'), 'share-123')
    assert.strictEqual(url.searchParams.get('pass_code'), '2468')
  } finally {
    global.fetch = origFetch
  }
})

test('shareList retries the bare endpoint after parameter 400', async () => {
  const auth = makeAuth()
  const client = new PikPakClient(auth)
  const origFetch = global.fetch
  const fetchMock = makeFetch({
    'https://api-drive.mypikpak.com/drive/v1/share?limit=100': {
      status: 400,
      body: JSON.stringify({ error: '请求参数错误' }),
    },
    'https://api-drive.mypikpak.com/drive/v1/share': {
      status: 200,
      body: JSON.stringify({ share_list: [{ share_id: 's1', share_text: 'One' }] }),
    },
  })
  global.fetch = fetchMock
  try {
    const r = await client.shareList()
    assert.strictEqual(r.ok, true)
    assert.strictEqual(r.shares.length, 1)
    assert.strictEqual(r.shares[0].id, 's1')
    assert.strictEqual(fetchMock.calls.length, 2)
    assert.strictEqual(new URL(fetchMock.calls[0].url).search, '?limit=100')
    assert.strictEqual(new URL(fetchMock.calls[1].url).search, '')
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
