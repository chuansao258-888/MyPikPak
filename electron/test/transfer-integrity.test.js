'use strict'

const test = require('node:test')
const assert = require('node:assert')
const crypto = require('node:crypto')
const fs = require('node:fs')
const os = require('node:os')
const path = require('node:path')
const { UploadJob } = require('../services/transfers/upload-job')
const { DownloadJob } = require('../services/transfers/download-job')

function digest(value) {
  return crypto.createHash('sha256').update(value).digest('hex')
}

function response(status, body = [], headers = {}) {
  const normalized = new Map(Object.entries(headers).map(([name, value]) => [name.toLowerCase(), String(value)]))
  return {
    ok: status >= 200 && status < 300,
    status,
    body,
    headers: { get: (name) => normalized.get(String(name).toLowerCase()) || '' },
  }
}

function waitFor(job, start) {
  return new Promise((resolve, reject) => {
    job.once('finished', resolve)
    job.once('failed', (reason) => reject(new Error(reason)))
    start()
  })
}

function controlledBytes() {
  return Buffer.from(Array.from({ length: 32 * 1024 + 19 }, (_, index) => (index * 37 + 11) % 256))
}

test('controlled chunk upload followed by download preserves SHA256', async (t) => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'pikpak-integrity-'))
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }))
  const source = path.join(dir, 'source.bin')
  const destination = path.join(dir, 'downloaded.bin')
  const original = controlledBytes()
  const uploadedChunks = []
  fs.writeFileSync(source, original)

  const upload = new UploadJob(source, 'parent', {
    chunkSize: 4093,
    probeRequest: async () => JSON.stringify({ upload_url: 'https://upload.invalid/session', file_id: 'file-1' }),
    transport: async (_url, options) => {
      uploadedChunks.push(Buffer.from(options.body))
      return response(200)
    },
  })
  await waitFor(upload, () => upload.start(1))
  const uploaded = Buffer.concat(uploadedChunks)

  const download = new DownloadJob('file-1', 'https://download.invalid/object', destination, {
    transport: async () => response(200, [uploaded.subarray(0, 5000), uploaded.subarray(5000)], {
      'content-length': uploaded.length,
    }),
  })
  await waitFor(download, () => download.start(null, 1))

  assert.strictEqual(digest(uploaded), digest(original))
  assert.strictEqual(digest(fs.readFileSync(destination)), digest(original))
})

test('resumed CDN failover download preserves SHA256 without duplicating bytes', async (t) => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'pikpak-integrity-'))
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }))
  const destination = path.join(dir, 'resumed.bin')
  const original = controlledBytes()
  const split = 7777
  fs.writeFileSync(`${destination}.part`, original.subarray(0, split))
  let calls = 0

  const download = new DownloadJob('file-2', 'https://dl-a10b-0859.mypikpak.com/object', destination, {
    transport: async (_url, options) => {
      calls += 1
      assert.strictEqual(options.headers.Range, `bytes=${split}-`)
      if (calls === 1) return response(503)
      return response(206, [original.subarray(split, split + 4096), original.subarray(split + 4096)], {
        'content-length': original.length - split,
        'content-range': `bytes ${split}-${original.length - 1}/${original.length}`,
      })
    },
  })
  await waitFor(download, () => download.start(null, 1))

  assert.ok(calls >= 2)
  assert.strictEqual(digest(fs.readFileSync(destination)), digest(original))
  assert.strictEqual(fs.existsSync(`${destination}.part`), false)
})
