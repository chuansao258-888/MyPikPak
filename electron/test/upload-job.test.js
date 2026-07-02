const test = require('node:test')
const assert = require('node:assert')
const crypto = require('node:crypto')
const fs = require('node:fs')
const os = require('node:os')
const path = require('node:path')
const {
  UploadJob,
  GCID_BLOCK_SIZE,
  buildProbeRequest,
  parseProbeResponse,
  calculateUploadHashes,
  calculateUploadHashesAsync,
  calculateGcid,
  buildOssPutRequest,
} = require('../services/transfers/upload-job')

function tempFile(name, data) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'pikpak-upload-'))
  const file = path.join(dir, name)
  fs.writeFileSync(file, data)
  return file
}

function response(status, body = '') {
  return {
    ok: status >= 200 && status < 300,
    status,
    text: async () => body,
  }
}

test('calculateGcid matches the small-file SHA1 rule and returns payload SHA256', () => {
  const file = tempFile('small.txt', 'hello')

  const hashes = calculateUploadHashes(file)

  assert.strictEqual(calculateGcid(file), crypto.createHash('sha1').update('hello').digest('hex'))
  assert.strictEqual(hashes.payloadSha256, crypto.createHash('sha256').update('hello').digest('hex'))
})

test('calculateGcid hashes large files as SHA1 of per-block SHA1 digests', () => {
  const first = Buffer.alloc(GCID_BLOCK_SIZE, 'a')
  const second = Buffer.from('tail')
  const file = tempFile('large.bin', Buffer.concat([first, second]))
  const expected = crypto.createHash('sha1')
    .update(crypto.createHash('sha1').update(first).digest())
    .update(crypto.createHash('sha1').update(second).digest())
    .digest('hex')

  assert.strictEqual(calculateGcid(file), expected)
})

test('calculateUploadHashesAsync matches the synchronous helper', async () => {
  const file = tempFile('async-large.bin', Buffer.concat([
    Buffer.alloc(GCID_BLOCK_SIZE, 'x'),
    Buffer.from('tail'),
  ]))

  assert.deepStrictEqual(await calculateUploadHashesAsync(file), calculateUploadHashes(file))
})

test('buildProbeRequest matches the resumable upload probe shape', () => {
  const req = buildProbeRequest('movie.mkv', 'parent', 123, 'abcd')
  const body = JSON.parse(req.body)

  assert.strictEqual(req.method, 'POST')
  assert.match(req.url, /\/drive\/v1\/files$/)
  assert.strictEqual(req.headers['Content-Type'], 'application/json')
  assert.strictEqual(body.kind, 'drive#file')
  assert.strictEqual(body.name, 'movie.mkv')
  assert.strictEqual(body.parent_id, 'parent')
  assert.strictEqual(body.size, 123)
  assert.strictEqual(body.upload_type, 'UPLOAD_TYPE_RESUMABLE')
  assert.strictEqual(body.hash, 'ABCD')
  assert.deepStrictEqual(body.objProvider, { provider: 'UPLOAD_TYPE_UNKNOWN' })
})

test('parseProbeResponse handles completed, upload_url, and OSS session shapes', () => {
  const completed = parseProbeResponse(JSON.stringify({ file: { id: 'f1', phase: 'PHASE_TYPE_COMPLETE' } }))
  assert.strictEqual(completed.ok, true)
  assert.strictEqual(completed.completed, true)
  assert.strictEqual(completed.fileId, 'f1')

  const resumable = parseProbeResponse(JSON.stringify({ data: { upload_url: 'https://upload.example/u', file_id: 'f2' } }))
  assert.strictEqual(resumable.ok, true)
  assert.strictEqual(resumable.uploadUrl, 'https://upload.example/u')
  assert.strictEqual(resumable.fileId, 'f2')

  const oss = parseProbeResponse(JSON.stringify({
    resumable: {
      params: {
        access_key_id: 'ak',
        access_key_secret: 'sk',
        bucket: 'bucket',
        endpoint: 'oss.example.com',
        key: 'dir/movie.mkv',
        security_token: 'token',
      },
    },
  }))
  assert.strictEqual(oss.ok, true)
  assert.strictEqual(oss.oss.accessKeyId, 'ak')

  const bad = parseProbeResponse(JSON.stringify({ upload_url: 'not a url' }))
  assert.strictEqual(bad.ok, false)
})

test('buildOssPutRequest signs a deterministic AWS4-compatible PUT request', () => {
  const req = buildOssPutRequest({
    accessKeyId: 'AKID',
    accessKeySecret: 'SECRET',
    bucket: 'bucket',
    endpoint: 'https://oss.example.com',
    key: 'dir/movie file.mkv',
    securityToken: 'TOKEN',
  }, 5, 'ABCDEF', new Date(Date.UTC(2024, 0, 2, 3, 4, 5)))

  assert.strictEqual(req.url, 'https://bucket.oss.example.com/dir/movie%20file.mkv')
  assert.strictEqual(req.headers['x-amz-date'], '20240102T030405Z')
  assert.strictEqual(req.headers['x-amz-content-sha256'], 'abcdef')
  assert.strictEqual(req.headers['x-amz-security-token'], 'TOKEN')
  assert.match(
    req.headers.Authorization,
    /^AWS4-HMAC-SHA256 Credential=AKID\/20240102\/pikpak\/s3\/aws4_request, SignedHeaders=host;x-amz-content-sha256;x-amz-date;x-amz-security-token, Signature=[0-9a-f]{64}$/
  )
})

test('UploadJob sends probe then chunk PUT requests with auth customizer headers', async () => {
  const file = tempFile('movie.bin', 'abcdef')
  const calls = []
  const job = new UploadJob(file, 'parent', {
    chunkSize: 3,
    requestCustomizer: (req) => {
      req.headers.Authorization = 'Bearer token'
    },
    fetchImpl: async (url, opts) => {
      calls.push({ url, method: opts.method, headers: opts.headers, body: opts.body })
      if (calls.length === 1) {
        return response(200, JSON.stringify({ upload_url: 'https://upload.example/u', file_id: 'file-1' }))
      }
      return response(200, '')
    },
  })
  const progress = []
  job.on('progress', (done, total) => progress.push([done, total]))

  await new Promise((resolve, reject) => {
    job.on('finished', resolve)
    job.on('failed', reject)
    job.start()
  })

  assert.strictEqual(calls.length, 3)
  assert.strictEqual(calls[0].method, 'POST')
  assert.strictEqual(calls[0].headers.Authorization, 'Bearer token')
  assert.strictEqual(calls[1].headers['Content-Range'], 'bytes 0-2/6')
  assert.strictEqual(calls[1].headers.Authorization, 'Bearer token')
  assert.strictEqual(Buffer.from(calls[1].body).toString('utf8'), 'abc')
  assert.strictEqual(calls[2].headers['Content-Range'], 'bytes 3-5/6')
  assert.deepStrictEqual(progress.at(-1), [6, 6])
})
