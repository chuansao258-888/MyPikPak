'use strict'

const test = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const os = require('node:os')
const path = require('node:path')
const { DownloadJob } = require('../services/transfers/download-job')

function tempDir() {
  return fs.mkdtempSync(path.join(os.tmpdir(), 'pikpak-refresh-'))
}

function ok(text) {
  return {
    status: 200,
    ok: true,
    headers: new Map([['content-length', String(Buffer.byteLength(text))]]),
    body: {
      async *[Symbol.asyncIterator]() {
        yield Buffer.from(text)
      },
    },
  }
}

function status(code) {
  return { status: code, ok: false, headers: new Map(), body: null }
}

// Bounded on purpose: a job that never reaches a terminal event is a defect,
// and it must surface as a failed assertion rather than a hung run.
function settled(job, timeoutMs = 2000) {
  return new Promise((resolve, reject) => {
    const timer = setTimeout(
      () => reject(new Error('job never reached a terminal event; it is retrying without bound')),
      timeoutMs
    )
    const done = (value) => { clearTimeout(timer); resolve(value) }
    job.on('finished', (dest, attempt) => done({ kind: 'finished', dest, attempt }))
    job.on('failed', (reason, attempt) => done({ kind: 'failed', reason, attempt }))
  })
}

function run(options) {
  const dir = tempDir()
  const dest = path.join(dir, 'file.bin')
  const requested = []
  const resolved = []
  const responses = (options.responses || []).slice()
  // A real CDN host list is long; `always` lets a test exhaust failover without
  // hand-writing every response.
  const queuedUrl = options.url || 'https://dl-a10b-0.example.com/queued?sig=QUEUED'
  const job = new DownloadJob(options.fileId, queuedUrl, dest, {
    transport: async (url) => {
      requested.push(url)
      if (options.always) return options.always()
      const next = responses.shift()
      if (typeof next === 'function') return next()
      if (!next) throw new Error('transport called more times than the test allows')
      return next
    },
    resolveUrl: options.resolveUrl && ((fileId) => {
      resolved.push(fileId)
      return options.resolveUrl(fileId)
    }),
  })
  return { job, dir, dest, requested, resolved, cleanup: () => fs.rmSync(dir, { recursive: true, force: true }) }
}

test('the first connection reuses the link it was queued with and costs no extra API call', async () => {
  const ctx = run({
    fileId: 'file-1',
    resolveUrl: async () => 'https://dl-a10b-0.example.com/fresh?sig=FRESH',
    responses: [ok('payload')],
  })
  const done = settled(ctx.job)
  ctx.job.start(undefined, 1)
  const result = await done

  assert.equal(result.kind, 'finished')
  // The caller resolved this link moments earlier; resolving again would double
  // the API cost of every queued download for no benefit.
  assert.deepEqual(ctx.resolved, [])
  assert.equal(ctx.requested.length, 1)
  assert.ok(ctx.requested[0].includes('sig=QUEUED'))
  ctx.cleanup()
})

for (const code of [403, 410]) {
  test(`an expired link reported as ${code} is refreshed once and retried`, async () => {
    const ctx = run({
      fileId: 'file-1',
      resolveUrl: async () => 'https://dl-a10b-0.example.com/fresh?sig=FRESH',
      responses: [status(code), ok('payload')],
    })
    const done = settled(ctx.job)
    ctx.job.start(undefined, 1)
    const result = await done

    assert.equal(result.kind, 'finished')
    assert.deepEqual(ctx.resolved, ['file-1'], 'exactly one refresh, driven by the expiry')
    assert.ok(ctx.requested[0].includes('sig=QUEUED'))
    assert.ok(ctx.requested[1].includes('sig=FRESH'), 'the retry must use the newly signed link')
    ctx.cleanup()
  })
}

test('re-signing is tried before host rotation, not after it', async () => {
  const ctx = run({
    fileId: 'file-1',
    url: 'https://dl-a10b-0.mypikpak.com/queued?sig=QUEUED',
    resolveUrl: async () => 'https://dl-a10b-0.mypikpak.com/fresh?sig=FRESH',
    always: () => status(403),
  })
  const done = settled(ctx.job, 4000)
  ctx.job.start(undefined, 1)
  await done

  // Order matters: a dead signature makes host rotation pointless, so the
  // refresh must consume the first retry.
  assert.equal(new URL(ctx.requested[0]).hostname, new URL(ctx.requested[1]).hostname)
  assert.ok(ctx.requested[0].includes('sig=QUEUED'))
  assert.ok(ctx.requested[1].includes('sig=FRESH'))
  ctx.cleanup()
})

test('after its one refresh, a still-expired link falls back to other CDN hosts', async () => {
  const ctx = run({
    fileId: 'file-1',
    url: 'https://dl-a10b-0.mypikpak.com/queued?sig=QUEUED',
    resolveUrl: async () => 'https://dl-a10b-0.mypikpak.com/fresh?sig=FRESH',
    always: () => status(403),
  })
  const done = settled(ctx.job, 4000)
  ctx.job.start(undefined, 1)
  const result = await done

  assert.equal(result.kind, 'failed', 'the job must terminate, not retry forever')
  // Exactly one refresh per attempt: repeated refreshing would reset the
  // failover cursor every round and loop indefinitely.
  assert.deepEqual(ctx.resolved, ['file-1'])
  const hosts = new Set(ctx.requested.map((url) => new URL(url).hostname))
  assert.ok(hosts.size > 1, `expected failover across hosts, saw ${hosts.size}`)
  // Everything after the refresh must carry the new signature.
  const afterRefresh = ctx.requested.slice(2)
  assert.ok(afterRefresh.length > 0)
  assert.ok(afterRefresh.every((url) => url.includes('sig=FRESH')))
  ctx.cleanup()
})

test('without a resolver an expired link still rotates CDN hosts as it did before', async () => {
  const ctx = run({
    fileId: 'file-1',
    url: 'https://dl-a10b-0.mypikpak.com/queued?sig=QUEUED',
    resolveUrl: null,
    always: () => status(403),
  })
  const done = settled(ctx.job, 4000)
  ctx.job.start(undefined, 1)
  const result = await done

  assert.equal(result.kind, 'failed')
  const hosts = new Set(ctx.requested.map((url) => new URL(url).hostname))
  assert.ok(hosts.size > 1, `failover must not regress; saw ${hosts.size} host(s)`)
  ctx.cleanup()
})

test('a resume gets its own refresh allowance rather than reusing the previous one', async () => {
  let issued = 0
  const ctx = run({
    fileId: 'file-1',
    resolveUrl: async () => `https://dl-a10b-0.example.com/v${++issued}?sig=S${issued}`,
    responses: [status(403), ok('first'), ok('second')],
  })
  const first = settled(ctx.job)
  ctx.job.start(undefined, 1)
  await first
  assert.deepEqual(ctx.resolved, ['file-1'], 'attempt 1 refreshed once, driven by the expiry')

  ctx.job.paused = false
  ctx.job.done = 0
  fs.rmSync(ctx.dest, { force: true })
  const second = settled(ctx.job)
  ctx.job.resume(2)
  await second

  // A new attempt restores the allowance; otherwise a resumed job could never
  // re-sign an expired link.
  assert.equal(ctx.resolved.length, 2)
  assert.ok(ctx.requested.at(-1).includes('sig=S2'))
  ctx.cleanup()
})

test('a non-CDN host has nothing to fail over to and stops after its one refresh', async () => {
  // buildFailoverUrls only expands recognised CDN shards, so this URL has a
  // single candidate; the refresh must not invent extra attempts.
  const ctx = run({
    fileId: 'file-1',
    url: 'https://files.example.com/queued?sig=QUEUED',
    resolveUrl: async () => 'https://files.example.com/fresh?sig=FRESH',
    always: () => status(403),
  })
  const done = settled(ctx.job, 4000)
  ctx.job.start(undefined, 1)
  const result = await done

  assert.equal(result.kind, 'failed')
  assert.equal(ctx.requested.length, 2, 'original attempt plus exactly one refreshed retry')
  assert.deepEqual(ctx.resolved, ['file-1'])
  ctx.cleanup()
})

test('a failing resolver fails the job with a message that cannot carry a signed URL', async () => {
  const ctx = run({
    fileId: 'file-1',
    resolveUrl: async () => {
      throw new Error('upstream said https://dl-a10b-0.example.com/leak?sig=SECRET')
    },
    responses: [status(403)],
  })
  const done = settled(ctx.job)
  ctx.job.start(undefined, 1)
  const result = await done

  assert.equal(result.kind, 'failed')
  assert.equal(result.reason, 'download link could not be refreshed')
  assert.ok(!result.reason.includes('SECRET'))
  assert.ok(!result.reason.toLowerCase().includes('http'))
  // The refreshed retry never went out, because there was no usable link.
  assert.equal(ctx.requested.length, 1)
  ctx.cleanup()
})

test('a resolver returning junk fails without issuing the retry request', async () => {
  const ctx = run({
    fileId: 'file-1',
    resolveUrl: async () => 'not-a-url',
    responses: [status(403)],
  })
  const done = settled(ctx.job)
  ctx.job.start(undefined, 1)
  const result = await done

  assert.equal(result.kind, 'failed')
  assert.equal(result.reason, 'download link could not be refreshed')
  assert.equal(ctx.requested.length, 1)
  ctx.cleanup()
})

test('a job without a resolver keeps its original link and its old behaviour', async () => {
  const ctx = run({ fileId: 'file-1', resolveUrl: null, responses: [ok('payload')] })
  const done = settled(ctx.job)
  ctx.job.start(undefined, 1)
  const result = await done

  assert.equal(result.kind, 'finished')
  assert.equal(ctx.resolved.length, 0)
  assert.ok(ctx.requested[0].includes('sig=QUEUED'))
  ctx.cleanup()
})

test('a job with a resolver but no fileId never attempts a refresh', async () => {
  const ctx = run({
    fileId: '',
    resolveUrl: async () => 'https://dl-a10b-0.example.com/fresh?sig=FRESH',
    responses: [status(403), status(403), status(403), status(403), status(403), status(403)],
  })
  const done = settled(ctx.job)
  ctx.job.start(undefined, 1)
  const result = await done

  assert.equal(result.kind, 'failed')
  assert.equal(ctx.resolved.length, 0)
  assert.ok(ctx.requested.every((url) => url.includes('sig=QUEUED')))
  ctx.cleanup()
})

test('resuming a job re-signs the link rather than replaying the queued one', async () => {
  const ctx = run({
    fileId: 'file-1',
    resolveUrl: async () => 'https://dl-a10b-0.example.com/fresh?sig=FRESH',
    responses: [ok('first'), ok('second')],
  })
  const first = settled(ctx.job)
  ctx.job.start(undefined, 1)
  await first
  assert.deepEqual(ctx.resolved, [], 'the first connection still costs no refresh')

  // A resume is the case an expiring link actually broke: it can happen long
  // after the link was minted.
  ctx.job.paused = false
  ctx.job.done = 0
  fs.rmSync(ctx.dest, { force: true })
  const second = settled(ctx.job)
  ctx.job.resume(2)
  await second

  assert.deepEqual(ctx.resolved, ['file-1'])
  assert.ok(ctx.requested[1].includes('sig=FRESH'))
  ctx.cleanup()
})

test('the refresh rebuilds the failover list from the new signature', async () => {
  const ctx = run({
    fileId: 'file-1',
    url: 'https://dl-a10b-0.mypikpak.com/queued?sig=QUEUED',
    resolveUrl: async () => 'https://dl-a10b-0.mypikpak.com/fresh?sig=FRESH',
    always: () => status(403),
  })
  const done = settled(ctx.job, 4000)
  ctx.job.start(undefined, 1)
  await done

  // Rotation after the refresh must carry the valid signature, otherwise every
  // remaining host is tried with a link that is already known to be dead.
  const rotated = ctx.requested.slice(2)
  assert.ok(rotated.length > 0, 'expected host rotation after the refresh')
  assert.ok(rotated.every((url) => url.includes('sig=FRESH')))
  assert.ok(new Set(rotated.map((url) => new URL(url).hostname)).size > 1)
  ctx.cleanup()
})

test('refreshing still works when the job is started without an attempt number', async () => {
  // `start()` normalises a missing attempt to 0. If the per-attempt sentinels
  // also start at 0 they read as "already used" and silently disable the whole
  // refresh feature -- no error, no failure, just a stale link on every host.
  const ctx = run({
    fileId: 'file-1',
    url: 'https://dl-a10b-0.mypikpak.com/queued?sig=QUEUED',
    resolveUrl: async () => 'https://dl-a10b-0.mypikpak.com/fresh?sig=FRESH',
    always: () => status(403),
  })
  const done = settled(ctx.job, 4000)
  ctx.job.start()
  await done

  assert.deepEqual(ctx.resolved, ['file-1'], 'exactly one refresh, same as an attempt-numbered run')
  const afterRefresh = ctx.requested.slice(2)
  assert.ok(afterRefresh.length > 0)
  assert.ok(afterRefresh.every((url) => url.includes('sig=FRESH')))
  ctx.cleanup()
})

test('the download job takes its resolver by injection and never reaches for the API client', () => {
  const source = fs.readFileSync(
    path.join(__dirname, '..', 'services', 'transfers', 'download-job.js'),
    'utf8'
  )
  // endpoint-config is pure static CDN data and predates this phase; the client
  // and transport are what must stay out of the job.
  assert.doesNotMatch(source, /require\([^)]*pikpak-client[^)]*\)/)
  assert.doesNotMatch(source, /require\([^)]*pikpak-api-transport[^)]*\)/)
  assert.match(source, /this\.resolveUrl = typeof options\.resolveUrl === 'function'/)
})

test('a cancel landing during the refresh stops before the retry request goes out', async () => {
  const ctx = run({
    fileId: 'file-1',
    resolveUrl: async () => {
      ctx.job.cancel()
      return 'https://dl-a10b-0.example.com/fresh?sig=FRESH'
    },
    responses: [status(403)],
  })
  let terminal = null
  ctx.job.on('finished', () => { terminal = 'finished' })
  ctx.job.on('failed', () => { terminal = 'failed' })
  ctx.job.start(undefined, 1)
  await new Promise((resolve) => setTimeout(resolve, 60))

  assert.equal(ctx.requested.length, 1, 'only the original request; the retry was cancelled')
  assert.equal(terminal, null, 'a cancelled job reports through the manager, not a terminal event')
  ctx.cleanup()
})
