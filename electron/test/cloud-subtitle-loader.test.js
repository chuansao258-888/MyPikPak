const test = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const os = require('node:os')
const path = require('node:path')
const {
  CloudSubtitleLoader,
  validateCloudSubtitleRequest,
} = require('../services/player/cloud-subtitle-loader')

function responseFrom(chunks, options = {}) {
  return {
    ok: options.ok !== false,
    status: options.status || 200,
    headers: {
      get(name) {
        return String(name).toLowerCase() === 'content-length'
          ? (options.contentLength == null ? null : String(options.contentLength))
          : null
      },
    },
    body: new ReadableStream({
      start(controller) {
        for (const chunk of chunks) controller.enqueue(Buffer.from(chunk))
        if (options.streamError) controller.error(new Error('private stream failure'))
        else controller.close()
      },
    }),
  }
}

function makeTempRoot(t) {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'pikpak-cloud-subtitle-test-'))
  t.after(() => fs.rmSync(root, { recursive: true, force: true }))
  return root
}

function filesBelow(root) {
  if (!fs.existsSync(root)) return []
  return fs.readdirSync(root, { recursive: true, withFileTypes: true })
    .filter((entry) => entry.isFile())
    .map((entry) => entry.name)
}

test('cloud subtitle request validation accepts only bounded safe DTOs', () => {
  assert.deepStrictEqual(
    validateCloudSubtitleRequest(' subtitle-id ', ' captions.ASS ', ' media-id '),
    { subtitleFileId: 'subtitle-id', subtitleName: 'captions.ASS', expectedMediaFileId: 'media-id', extension: '.ass' }
  )
  for (const args of [
    ['', 'captions.srt', 'media-id'],
    ['subtitle-id', 'captions.txt', 'media-id'],
    ['subtitle-id', '../captions.srt', 'media-id'],
    ['subtitle-id', 'bad\u0000name.srt', 'media-id'],
    ['subtitle-id', 'captions.srt', ''],
    ['x'.repeat(1025), 'captions.srt', 'media-id'],
    ['subtitle-id', `${'x'.repeat(252)}.srt`, 'media-id'],
  ]) {
    assert.throws(() => validateCloudSubtitleRequest(...args), /cloud subtitle request is invalid|unsupported subtitle format/)
  }
})

test('cloud subtitle loader downloads HTTPS data without credentials and releases owned temp files', async (t) => {
  const root = makeTempRoot(t)
  const calls = []
  const loader = new CloudSubtitleLoader({
    tempRoot: root,
    resolveFileUrl: async () => 'https://cdn.example.test/signed?token=private',
    fetch: async (url, options) => {
      calls.push({ url, options })
      return responseFrom(['hello subtitle'], { contentLength: 14 })
    },
  })

  const result = await loader.download('subtitle-id', 'captions.srt')
  assert.strictEqual(fs.readFileSync(result.path, 'utf8'), 'hello subtitle')
  assert.strictEqual(result.name, 'captions.srt')
  assert.strictEqual(calls.length, 1)
  assert.strictEqual(calls[0].options.redirect, 'error')
  assert.strictEqual(calls[0].options.credentials, 'omit')
  assert.strictEqual(calls[0].options.referrerPolicy, 'no-referrer')
  assert.ok(calls[0].options.signal)
  assert.ok(!calls[0].options.headers || !calls[0].options.headers.Authorization)

  loader.release(result.path)
  assert.deepStrictEqual(filesBelow(root), [])
})

test('cloud subtitle loader rejects unsafe URL, HTTP/body and size boundaries without residue', async (t) => {
  const cases = [
    {
      name: 'non HTTPS',
      resolveFileUrl: async () => 'http://private.example.test/captions.srt',
      fetch: async () => { throw new Error('must not fetch') },
      code: 'cloud_subtitle_url_invalid',
    },
    {
      name: 'HTTP failure',
      fetch: async () => responseFrom([], { ok: false, status: 403 }),
      code: 'cloud_subtitle_http_failed',
    },
    {
      name: 'malformed HTTP status',
      fetch: async () => ({ ok: true, headers: { get: () => null }, body: new ReadableStream() }),
      code: 'cloud_subtitle_http_failed',
    },
    {
      name: 'missing body',
      fetch: async () => ({ ok: true, status: 200, headers: { get: () => null }, body: null }),
      code: 'cloud_subtitle_body_invalid',
    },
    {
      name: 'declared oversize',
      fetch: async () => responseFrom(['1234'], { contentLength: 5 }),
      code: 'cloud_subtitle_too_large',
    },
    {
      name: 'streamed oversize',
      fetch: async () => responseFrom(['123', '456']),
      code: 'cloud_subtitle_too_large',
    },
    {
      name: 'interrupted stream',
      fetch: async () => responseFrom(['123'], { streamError: true }),
      code: 'cloud_subtitle_download_failed',
    },
  ]

  for (const item of cases) {
    await t.test(item.name, async (t) => {
      const root = makeTempRoot(t)
      const loader = new CloudSubtitleLoader({
        tempRoot: root,
        maxBytes: 4,
        resolveFileUrl: item.resolveFileUrl || (async () => 'https://cdn.example.test/private'),
        fetch: item.fetch,
      })
      await assert.rejects(loader.download('subtitle-id', 'captions.srt'), (error) => {
        assert.strictEqual(error.code, item.code)
        assert.doesNotMatch(`${error.message} ${error.stack}`, /private\.example|cdn\.example|signed\?|pikpak-cloud-subtitle-test/)
        return true
      })
      assert.deepStrictEqual(filesBelow(root), [])
    })
  }
})

test('cloud subtitle loader sanitizes temp-directory write failure', async (t) => {
  const root = makeTempRoot(t)
  const loader = new CloudSubtitleLoader({
    tempRoot: path.join(root, 'missing', 'parent'),
    resolveFileUrl: async () => 'https://cdn.example.test/private',
    fetch: async () => responseFrom(['subtitle']),
  })
  await assert.rejects(loader.download('subtitle-id', 'captions.srt'), (error) => {
    assert.strictEqual(error.code, 'cloud_subtitle_write_failed')
    assert.doesNotMatch(error.message, /missing|pikpak-cloud-subtitle-test/)
    return true
  })
  assert.deepStrictEqual(filesBelow(root), [])
})

test('cloud subtitle loader aborts a timed-out fetch with a stable private error', async (t) => {
  const root = makeTempRoot(t)
  let observedAbort = false
  const loader = new CloudSubtitleLoader({
    tempRoot: root,
    timeoutMs: 10,
    resolveFileUrl: async () => 'https://cdn.example.test/private',
    fetch: async (_url, options) => new Promise((_resolve, reject) => {
      options.signal.addEventListener('abort', () => {
        observedAbort = true
        reject(new Error('private timeout transport'))
      }, { once: true })
    }),
  })

  await assert.rejects(loader.download('subtitle-id', 'captions.srt'), { code: 'cloud_subtitle_timeout' })
  assert.strictEqual(observedAbort, true)
  assert.deepStrictEqual(filesBelow(root), [])
})

test('cloud subtitle timeout remains active while the response body is streaming', async (t) => {
  const root = makeTempRoot(t)
  const loader = new CloudSubtitleLoader({
    tempRoot: root,
    timeoutMs: 10,
    resolveFileUrl: async () => 'https://cdn.example.test/private',
    fetch: async (_url, options) => {
      let streamController
      const body = new ReadableStream({ start(controller) { streamController = controller } })
      options.signal.addEventListener('abort', () => streamController.error(new Error('private stalled body')), { once: true })
      return { ok: true, status: 200, headers: { get: () => null }, body }
    },
  })

  await assert.rejects(loader.download('subtitle-id', 'captions.srt'), { code: 'cloud_subtitle_timeout' })
  assert.deepStrictEqual(filesBelow(root), [])
})

test('cloud subtitle cleanup retries only loader-owned paths', async (t) => {
  const root = makeTempRoot(t)
  let failOnce = true
  const fileSystem = {
    ...fs,
    promises: fs.promises,
    rmSync(target, options) {
      if (failOnce && target.endsWith('.srt')) {
        failOnce = false
        throw new Error('busy')
      }
      return fs.rmSync(target, options)
    },
  }
  const loader = new CloudSubtitleLoader({
    tempRoot: root,
    fileSystem,
    resolveFileUrl: async () => 'https://cdn.example.test/private',
    fetch: async () => responseFrom(['subtitle']),
  })
  const result = await loader.download('subtitle-id', 'captions.srt')
  const unrelated = path.join(root, 'unrelated.srt')
  fs.writeFileSync(unrelated, 'keep')

  assert.strictEqual(loader.release(result.path), false)
  assert.ok(fs.existsSync(result.path))
  loader.retryCleanup()
  assert.ok(!fs.existsSync(result.path))
  assert.ok(fs.existsSync(unrelated), 'cleanup never deletes paths it did not create')
})
