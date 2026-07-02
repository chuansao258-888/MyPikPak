const test = require('node:test')
const assert = require('node:assert')
const fs = require('node:fs')
const os = require('node:os')
const path = require('node:path')
const { DownloadJob, buildFailoverUrls } = require('../services/transfers/download-job')

function tempPath(name) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'pikpak-download-'))
  return path.join(dir, name)
}

function response(status, body, headers = {}) {
  const lower = Object.fromEntries(Object.entries(headers).map(([k, v]) => [k.toLowerCase(), v]))
  return {
    ok: status >= 200 && status < 300,
    status,
    headers: { get: (name) => lower[String(name).toLowerCase()] || '' },
    body: [Buffer.from(body)],
  }
}

test('buildFailoverUrls expands PikPak CDN shards across backup domains', () => {
  const urls = buildFailoverUrls('https://dl-a10b-0859.mypikpak.com/path/file.bin?x=1')
  assert.strictEqual(urls[0].toString(), 'https://dl-a10b-0859.mypikpak.com/path/file.bin?x=1')
  assert.ok(urls.some((url) => url.hostname === 'dl-z01a-0027.pickpackapp.com'))
  assert.strictEqual(new Set(urls.map((url) => url.toString())).size, urls.length)
})

test('buildResumeRequest includes a Range header when a part file exists', () => {
  const dest = tempPath('movie.mkv')
  fs.writeFileSync(`${dest}.part`, 'abc')
  const job = new DownloadJob('f1', 'https://example.com/movie.mkv', dest)

  const req = job.buildResumeRequest()

  assert.strictEqual(req.headers.Range, 'bytes=3-')
  assert.strictEqual(req.headers.Accept, '*/*')
})

test('download writes the response to .part and finalizes the file', async () => {
  const dest = tempPath('movie.mkv')
  const calls = []
  const job = new DownloadJob('f1', 'https://example.com/movie.mkv', dest, {
    fetchImpl: async (url, opts) => {
      calls.push({ url, headers: opts.headers })
      return response(200, 'hello', { 'content-length': '5' })
    },
  })
  const progress = []
  job.on('progress', (done, total) => progress.push([done, total]))

  const finalPath = await new Promise((resolve, reject) => {
    job.on('finished', resolve)
    job.on('failed', reject)
    job.start()
  })

  assert.strictEqual(finalPath, dest)
  assert.strictEqual(fs.readFileSync(dest, 'utf8'), 'hello')
  assert.strictEqual(fs.existsSync(`${dest}.part`), false)
  assert.deepStrictEqual(progress.at(-1), [5, 5])
  assert.strictEqual(calls.length, 1)
})

test('download resets an existing part when a resumed request returns 200', async () => {
  const dest = tempPath('movie.mkv')
  fs.writeFileSync(`${dest}.part`, 'old')
  const job = new DownloadJob('f1', 'https://example.com/movie.mkv', dest, {
    fetchImpl: async (url, opts) => {
      assert.strictEqual(opts.headers.Range, 'bytes=3-')
      return response(200, 'new', { 'content-length': '3' })
    },
  })

  await new Promise((resolve, reject) => {
    job.on('finished', resolve)
    job.on('failed', reject)
    job.start()
  })

  assert.strictEqual(fs.readFileSync(dest, 'utf8'), 'new')
})

test('download retries the next CDN failover URL after a retryable server error', async () => {
  const dest = tempPath('movie.mkv')
  const seen = []
  const job = new DownloadJob('f1', 'https://dl-a10b-0859.mypikpak.com/movie.mkv', dest, {
    fetchImpl: async (url) => {
      seen.push(new URL(url).hostname)
      if (seen.length === 1) return response(503, '')
      return response(200, 'ok', { 'content-length': '2' })
    },
  })

  await new Promise((resolve, reject) => {
    job.on('finished', resolve)
    job.on('failed', reject)
    job.start()
  })

  assert.deepStrictEqual(seen.slice(0, 2), ['dl-a10b-0859.mypikpak.com', 'dl-a10b-0859.mypikpak.net'])
  assert.strictEqual(fs.readFileSync(dest, 'utf8'), 'ok')
})
