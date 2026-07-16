const test = require('node:test')
const assert = require('node:assert')
const { EventEmitter } = require('node:events')
const crypto = require('node:crypto')
const fs = require('node:fs')
const os = require('node:os')
const path = require('node:path')
const {
  UploadJob,
  buildProbeRequest,
  parseProbeResponse,
  calculateUploadHashesAsync,
  buildOssPutRequest,
} = require('../services/transfers/upload-job')
const { GCID_BLOCK_SIZE, calculateUploadHashes } = require('../services/transfers/upload-hash')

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

async function waitFor(predicate) {
  for (let index = 0; index < 100; index += 1) {
    if (predicate()) return
    await new Promise((resolve) => setTimeout(resolve, 2))
  }
  throw new Error('condition was not reached')
}

test('upload hash helper matches the small-file SHA1 rule and returns payload SHA256', () => {
  const file = tempFile('small.txt', 'hello')

  const hashes = calculateUploadHashes(file)

  assert.strictEqual(hashes.hash, crypto.createHash('sha1').update('hello').digest('hex'))
  assert.strictEqual(hashes.payloadSha256, crypto.createHash('sha256').update('hello').digest('hex'))
})

test('upload hash helper hashes large files as SHA1 of per-block SHA1 digests', () => {
  const first = Buffer.alloc(GCID_BLOCK_SIZE, 'a')
  const second = Buffer.from('tail')
  const file = tempFile('large.bin', Buffer.concat([first, second]))
  const expected = crypto.createHash('sha1')
    .update(crypto.createHash('sha1').update(first).digest())
    .update(crypto.createHash('sha1').update(second).digest())
    .digest('hex')

  assert.strictEqual(calculateUploadHashes(file).hash, expected)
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
  assert.strictEqual(req.headers['Content-Length'], undefined)
  assert.match(
    req.headers.Authorization,
    /^AWS4-HMAC-SHA256 Credential=AKID\/20240102\/pikpak\/s3\/aws4_request, SignedHeaders=host;x-amz-content-sha256;x-amz-date;x-amz-security-token, Signature=[0-9a-f]{64}$/
  )
})

test('UploadJob sends the probe through the API owner and keeps PikPak auth off chunk PUTs', async () => {
  const file = tempFile('movie.bin', 'abcdef')
  const probeCalls = []
  const dataCalls = []
  let authEpoch = 9
  const job = new UploadJob(file, 'parent', {
    expectedAuthEpoch: 9,
    getAuthEpoch: () => authEpoch,
    chunkSize: 3,
    probeRequest: async (request, options) => {
      probeCalls.push({ request, options })
      return JSON.stringify({ upload_url: 'https://upload.example/u', file_id: 'file-1' })
    },
    transport: async (url, opts) => {
      dataCalls.push({ url, method: opts.method, headers: opts.headers, body: opts.body })
      return response(200, '')
    },
  })
  const progress = []
  const phases = []
  job.on('progress', (done, total) => progress.push([done, total]))
  job.on('phase', (phase) => phases.push(phase))

  await new Promise((resolve, reject) => {
    job.on('finished', resolve)
    job.on('failed', reject)
    job.start()
  })

  assert.strictEqual(probeCalls.length, 1)
  assert.strictEqual(probeCalls[0].request.method, 'POST')
  assert.ok(probeCalls[0].options.signal)
  assert.strictEqual(probeCalls[0].options.expectedAuthEpoch, 9)
  assert.strictEqual(dataCalls.length, 2)
  assert.strictEqual(dataCalls[0].headers['Content-Range'], 'bytes 0-2/6')
  assert.strictEqual(dataCalls[0].headers['Content-Length'], undefined)
  assert.strictEqual(dataCalls[0].headers.Authorization, undefined)
  assert.strictEqual(Buffer.from(dataCalls[0].body).toString('utf8'), 'abc')
  assert.strictEqual(dataCalls[1].headers['Content-Range'], 'bytes 3-5/6')
  assert.strictEqual(dataCalls[1].headers['Content-Length'], undefined)
  assert.strictEqual(dataCalls[1].headers.Authorization, undefined)
  assert.deepStrictEqual(progress.at(-1), [6, 6])
  assert.deepStrictEqual(phases, ['hashing', 'connecting', 'transferring'])
})

test('instant upload completion never reports a transferring phase', async () => {
  const file = tempFile('instant.bin', 'hello')
  const job = new UploadJob(file, 'parent', {
    probeRequest: async () => JSON.stringify({ file: { id: 'instant', phase: 'PHASE_TYPE_COMPLETE' } }),
    transport: async () => response(200),
  })
  const phases = []
  job.on('phase', (phase) => phases.push(phase))

  await new Promise((resolve, reject) => {
    job.on('finished', resolve)
    job.on('failed', reject)
    job.start()
  })

  assert.deepStrictEqual(phases, ['hashing', 'connecting'])
  assert.strictEqual(job.bytesDone(), 5)
})

test('UploadJob never probes or sends data after its captured auth epoch changes', async () => {
  const file = tempFile('old-session.bin', 'abcdef')
  let epoch = 1
  let probes = 0
  let data = 0
  const job = new UploadJob(file, 'parent', {
    expectedAuthEpoch: 1,
    getAuthEpoch: () => epoch,
    probeRequest: async () => { probes += 1; return '{}' },
    transport: async () => { data += 1; return response(200) },
  })
  epoch = 2

  const failure = await new Promise((resolve) => {
    job.on('failed', resolve)
    job.start()
  })

  assert.match(failure, /auth session changed/i)
  assert.strictEqual(probes, 0)
  assert.strictEqual(data, 0)
})

test('OSS upload uses only AWS authorization and never PikPak bearer headers', async () => {
  const file = tempFile('oss.bin', 'hello')
  const calls = []
  const job = new UploadJob(file, 'parent', {
    probeRequest: async () => JSON.stringify({
      file: { id: 'file-oss' },
      resumable: {
        params: {
          access_key_id: 'AKID',
          access_key_secret: 'SECRET',
          bucket: 'bucket',
          endpoint: 'oss.example.com',
          key: 'dir/oss.bin',
          security_token: 'TOKEN',
        },
      },
    }),
    transport: async (url, options) => {
      calls.push({ url, options })
      return response(200)
    },
  })

  await new Promise((resolve, reject) => {
    job.on('finished', resolve)
    job.on('failed', reject)
    job.start()
  })

  assert.strictEqual(calls.length, 1)
  assert.match(calls[0].options.headers.Authorization, /^AWS4-HMAC-SHA256 /)
  assert.doesNotMatch(calls[0].options.headers.Authorization, /^Bearer /)
  assert.strictEqual(calls[0].options.headers['x-device-id'], undefined)
  assert.strictEqual(calls[0].options.headers['x-captcha-token'], undefined)
  assert.strictEqual(calls[0].options.headers['Content-Length'], undefined)
  assert.strictEqual(typeof calls[0].options.body.getReader, 'function')
  assert.strictEqual(calls[0].options.duplex, 'half')
})

test('rapid upload pause then resume restarts after the aborted probe settles', async () => {
  const file = tempFile('pause-resume.bin', 'hello')
  let probes = 0
  let firstStarted
  const started = new Promise((resolve) => { firstStarted = resolve })
  const job = new UploadJob(file, 'parent', {
    probeRequest: async (_request, options) => {
      probes += 1
      if (probes === 1) {
        firstStarted()
        return new Promise((_resolve, reject) => {
          options.signal.addEventListener('abort', () => {
            const error = new Error('aborted')
            error.name = 'AbortError'
            reject(error)
          }, { once: true })
        })
      }
      return JSON.stringify({ file: { id: 'f1', phase: 'PHASE_TYPE_COMPLETE' } })
    },
    transport: async () => response(200),
  })

  const finished = new Promise((resolve, reject) => {
    job.on('finished', resolve)
    job.on('failed', reject)
  })
  job.start()
  await started
  job.pause()
  job.resume()
  await finished

  assert.strictEqual(probes, 2)
  assert.strictEqual(job.bytesDone(), 5)
})

test('calculateUploadHashesAsync runs without main-thread createReadStream', async () => {
  const file = tempFile('worker-hash.bin', 'worker payload')
  const expected = calculateUploadHashes(file)
  const original = fs.createReadStream
  fs.createReadStream = () => { throw new Error('main-thread createReadStream used') }
  try {
    assert.deepStrictEqual(await calculateUploadHashesAsync(file), expected)
  } finally {
    fs.createReadStream = original
  }
})

test('chunk upload reads through an asynchronous FileHandle instead of readSync', async () => {
  const file = tempFile('async-read.bin', 'abcdef')
  const chunks = []
  const original = fs.readSync
  fs.readSync = () => { throw new Error('main-thread readSync used') }
  const job = new UploadJob(file, 'parent', {
    chunkSize: 3,
    probeRequest: async () => JSON.stringify({ upload_url: 'https://upload.example/u', file_id: 'file-1' }),
    transport: async (_url, options) => { chunks.push(Buffer.from(options.body)); return response(200) },
  })
  try {
    await new Promise((resolve, reject) => {
      job.on('finished', resolve)
      job.on('failed', reject)
      job.start()
    })
  } finally {
    fs.readSync = original
  }

  assert.strictEqual(Buffer.concat(chunks).toString('utf8'), 'abcdef')
})

test('pause and resume during hashing ignores the delayed old result and probes only the new attempt', async () => {
  const file = tempFile('delayed-hash.bin', 'hello')
  const resolvers = []
  const probes = []
  const phases = []
  const job = new UploadJob(file, 'parent', {
    hashFile: () => new Promise((resolve) => resolvers.push(resolve)),
    probeRequest: async (_request, options) => {
      probes.push(options)
      return JSON.stringify({ file: { id: 'instant', phase: 'PHASE_TYPE_COMPLETE' } })
    },
    transport: async () => response(200),
  })
  job.on('phase', (phase, attempt) => phases.push([phase, attempt]))
  const finished = new Promise((resolve, reject) => {
    job.on('finished', resolve)
    job.on('failed', reject)
  })

  job.start(1)
  await waitFor(() => resolvers.length === 1)
  job.pause()
  job.resume(2)
  resolvers[0]({ hash: 'old', payloadSha256: 'old' })
  await waitFor(() => resolvers.length === 2)
  resolvers[1]({ hash: 'new', payloadSha256: 'new' })
  await finished

  assert.strictEqual(probes.length, 1)
  assert.deepStrictEqual(phases.filter(([phase]) => phase === 'connecting'), [['connecting', 2]])
})

test('hash worker abort terminates the worker and rejects with AbortError', async () => {
  class FakeWorker extends EventEmitter {
    constructor(scriptPath, options) {
      super()
      this.scriptPath = scriptPath
      this.options = options
      this.terminateCalls = 0
      FakeWorker.instance = this
    }

    terminate() {
      this.terminateCalls += 1
      return Promise.resolve(1)
    }
  }
  const controller = new AbortController()
  const hashing = calculateUploadHashesAsync('fixture.bin', { Worker: FakeWorker, signal: controller.signal })

  controller.abort()

  await assert.rejects(hashing, { name: 'AbortError' })
  assert.match(FakeWorker.instance.scriptPath, /hash-worker\.js$/)
  assert.strictEqual(FakeWorker.instance.options.workerData.filePath, 'fixture.bin')
  assert.strictEqual(FakeWorker.instance.terminateCalls, 1)
})

test('cancel during hashing settles the job without probing or terminal job events', async () => {
  const file = tempFile('cancel-hash.bin', 'hello')
  let hashStarted
  let probes = 0
  let terminalEvents = 0
  const started = new Promise((resolve) => { hashStarted = resolve })
  const job = new UploadJob(file, 'parent', {
    hashFile: (_filePath, options) => new Promise((_resolve, reject) => {
      hashStarted()
      options.signal.addEventListener('abort', () => {
        const error = new Error('aborted')
        error.name = 'AbortError'
        reject(error)
      }, { once: true })
    }),
    probeRequest: async () => { probes += 1; return '{}' },
    transport: async () => response(200),
  })
  job.on('finished', () => { terminalEvents += 1 })
  job.on('failed', () => { terminalEvents += 1 })
  job.start(1)
  await started

  job.cancel()
  await waitFor(() => !job.running)

  assert.strictEqual(probes, 0)
  assert.strictEqual(terminalEvents, 0)
})
