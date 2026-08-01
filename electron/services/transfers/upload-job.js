'use strict'

const { EventEmitter } = require('node:events')
const crypto = require('node:crypto')
const fs = require('node:fs')
const path = require('node:path')
const { Readable, Transform } = require('node:stream')
const { Worker } = require('node:worker_threads')
const ec = require('../api/endpoint-config')
const { firstString } = require('../api/pikpak-helpers')

function objectValue(obj, key) {
  const value = obj && obj[key]
  return value && typeof value === 'object' && !Array.isArray(value) ? value : {}
}

function shaHex(algorithm, value) {
  return crypto.createHash(algorithm).update(value).digest('hex')
}

function hmac(key, message) {
  return crypto.createHmac('sha256', key).update(message).digest()
}

function endpointHost(endpoint) {
  const trimmed = String(endpoint || '').trim()
  if (/^https?:\/\//i.test(trimmed)) return new URL(trimmed).hostname
  return trimmed
}

function canonicalKeyPath(key) {
  return `/${String(key || '').split('/').map((part) => encodeURIComponent(part)).join('/')}`
}

function dateParts(nowUtc) {
  const d = nowUtc instanceof Date ? nowUtc : new Date(nowUtc)
  const yyyy = String(d.getUTCFullYear()).padStart(4, '0')
  const MM = String(d.getUTCMonth() + 1).padStart(2, '0')
  const dd = String(d.getUTCDate()).padStart(2, '0')
  const hh = String(d.getUTCHours()).padStart(2, '0')
  const mm = String(d.getUTCMinutes()).padStart(2, '0')
  const ss = String(d.getUTCSeconds()).padStart(2, '0')
  return { amzDate: `${yyyy}${MM}${dd}T${hh}${mm}${ss}Z`, dateStamp: `${yyyy}${MM}${dd}` }
}

function buildProbeRequest(name, parentId, size, hash = '') {
  const body = {
    kind: 'drive#file',
    name,
    parent_id: parentId,
    size,
    upload_type: 'UPLOAD_TYPE_RESUMABLE',
  }
  if (hash) {
    body.hash = String(hash).toUpperCase()
    body.objProvider = { provider: 'UPLOAD_TYPE_UNKNOWN' }
  }
  return {
    url: `https://${ec.driveHost()}/drive/v1/files`,
    method: 'POST',
    headers: { 'Content-Type': 'application/json', Accept: 'application/json' },
    body: JSON.stringify(body),
  }
}

function parseProbeResponse(raw) {
  let doc
  try {
    doc = JSON.parse(Buffer.isBuffer(raw) ? raw.toString('utf8') : String(raw))
  } catch (e) {
    return { ok: false, error: e.message }
  }
  if (!doc || typeof doc !== 'object' || Array.isArray(doc)) {
    return { ok: false, error: 'response is not an object' }
  }
  let root = doc
  if (root.data && typeof root.data === 'object' && !Array.isArray(root.data)) root = root.data

  const file = objectValue(root, 'file')
  const resumable = objectValue(root, 'resumable')
  const params = objectValue(resumable, 'params')
  const session = {
    ok: true,
    error: '',
    uploadUrl: firstString(root, ['upload_url', 'uploadUrl']),
    fileId: firstString(root, ['file_id', 'fileId']) || (typeof file.id === 'string' ? file.id : ''),
    completed: file.phase === 'PHASE_TYPE_COMPLETE',
    oss: {
      accessKeyId: firstString(params, ['access_key_id', 'accessKeyId']),
      accessKeySecret: firstString(params, ['access_key_secret', 'accessKeySecret']),
      bucket: typeof params.bucket === 'string' ? params.bucket : '',
      endpoint: typeof params.endpoint === 'string' ? params.endpoint : '',
      key: typeof params.key === 'string' ? params.key : '',
      securityToken: firstString(params, ['security_token', 'securityToken']),
    },
  }
  if (!session.uploadUrl) {
    if ((session.completed && session.fileId) || isValidOss(session.oss)) return session
    return { ok: false, error: 'response missing upload_url' }
  }
  try {
    const parsed = new URL(session.uploadUrl)
    if (!parsed.protocol) throw new Error('missing scheme')
  } catch {
    return { ok: false, error: 'response missing upload_url' }
  }
  return session
}

function isValidOss(oss) {
  return !!(oss && oss.accessKeyId && oss.accessKeySecret && oss.bucket &&
    oss.endpoint && oss.key && oss.securityToken)
}

function calculateUploadHashesAsync(filePath, options = {}) {
  const WorkerClass = options.Worker || Worker
  const signal = options.signal
  return new Promise((resolve, reject) => {
    if (signal && signal.aborted) return reject(uploadAbortError())
    const worker = new WorkerClass(path.join(__dirname, 'hash-worker.js'), { workerData: { filePath } })
    let settled = false
    const cleanup = () => {
      if (signal) signal.removeEventListener('abort', onAbort)
      worker.removeAllListeners()
    }
    const finish = (callback, value) => {
      if (settled) return
      settled = true
      cleanup()
      callback(value)
    }
    const onAbort = () => {
      Promise.resolve(worker.terminate()).catch(() => {})
      finish(reject, uploadAbortError())
    }
    worker.once('message', (message) => {
      if (message && message.ok) finish(resolve, message.value)
      else finish(reject, new Error(message && message.error ? message.error : 'upload hashing failed'))
    })
    worker.once('error', (error) => finish(reject, error))
    worker.once('exit', (code) => {
      if (!settled && code !== 0) finish(reject, new Error('upload hash worker stopped unexpectedly'))
    })
    if (signal) signal.addEventListener('abort', onAbort, { once: true })
  })
}

function buildOssPutRequest(params, size, payloadSha256, nowUtc = new Date()) {
  const host = `${params.bucket}.${endpointHost(params.endpoint)}`
  const canonicalUri = canonicalKeyPath(params.key)
  const { amzDate, dateStamp } = dateParts(nowUtc)
  const payloadHash = String(payloadSha256 || '').toLowerCase()
  const signedHeaders = 'host;x-amz-content-sha256;x-amz-date;x-amz-security-token'
  const canonicalHeaders =
    `host:${host}\n` +
    `x-amz-content-sha256:${payloadHash}\n` +
    `x-amz-date:${amzDate}\n` +
    `x-amz-security-token:${params.securityToken}\n`
  const canonicalRequest =
    `PUT\n${canonicalUri}\n\n${canonicalHeaders}\n${signedHeaders}\n${payloadHash}`
  const credentialScope = `${dateStamp}/pikpak/s3/aws4_request`
  const stringToSign =
    `AWS4-HMAC-SHA256\n${amzDate}\n${credentialScope}\n${shaHex('sha256', canonicalRequest)}`
  const signingKey = hmac(hmac(hmac(hmac(`AWS4${params.accessKeySecret}`, dateStamp), 'pikpak'), 's3'), 'aws4_request')
  const signature = crypto.createHmac('sha256', signingKey).update(stringToSign).digest('hex')
  const authorization =
    `AWS4-HMAC-SHA256 Credential=${params.accessKeyId}/${credentialScope}, ` +
    `SignedHeaders=${signedHeaders}, Signature=${signature}`

  return {
    url: `https://${host}${canonicalUri}`,
    method: 'PUT',
    headers: {
      Authorization: authorization,
      'x-amz-content-sha256': payloadHash,
      'x-amz-date': amzDate,
      'x-amz-security-token': params.securityToken,
      Accept: 'application/json',
    },
  }
}

function buildChunkRequest(uploadUrl, start, size, total) {
  return {
    url: uploadUrl,
    method: 'PUT',
    headers: {
      'Content-Range': `bytes ${start}-${start + size - 1}/${total}`,
      Accept: 'application/json',
    },
  }
}

function uploadAbortError() {
  const error = new Error('aborted')
  error.name = 'AbortError'
  return error
}

class UploadJob extends EventEmitter {
  constructor(filePath, parentId, options = {}) {
    super()
    this.filePath = filePath
    this.parentId = parentId || ''
    this.remoteName = String(options.remoteName || path.basename(filePath) || 'upload')
    this.chunkSize = options.chunkSize || (8 * 1024 * 1024)
    this.probeRequest = options.probeRequest || null
    this.transport = options.transport || null
    this.expectedAuthEpoch = options.expectedAuthEpoch
    this.getAuthEpoch = typeof options.getAuthEpoch === 'function' ? options.getAuthEpoch : null
    this.hashFile = typeof options.hashFile === 'function' ? options.hashFile : calculateUploadHashesAsync
    this.openFile = typeof options.openFile === 'function' ? options.openFile : fs.promises.open.bind(fs.promises)
    this.statFile = typeof options.statFile === 'function' ? options.statFile : fs.promises.stat.bind(fs.promises)
    this.controller = null
    this.paused = false
    this.canceled = false
    this.running = false
    this.restartRequested = false
    this.restartAttempt = 0
    this.attempt = 0
    this.uploaded = 0
    this.total = 0
    this.fileId = ''
  }

  setChunkSize(bytes) {
    if (bytes > 0) this.chunkSize = bytes
  }

  bytesDone() {
    return this.uploaded
  }

  bytesTotal() {
    return this.total
  }

  start(attempt) {
    if (this.running) return
    this.attempt = Number.isInteger(attempt) && attempt > 0 ? attempt : 0
    if (typeof this.transport !== 'function' || typeof this.probeRequest !== 'function') {
      this.emit('failed', 'network not wired', this.attempt)
      return
    }
    this.canceled = false
    this.paused = false
    this.restartRequested = false
    this.restartAttempt = 0
    this._run(this.attempt)
  }

  pause() {
    if (this.canceled || this.paused) return
    this.paused = true
    this.restartRequested = false
    if (this.controller) this.controller.abort()
  }

  resume(attempt) {
    if (this.canceled) return
    const nextAttempt = Number.isInteger(attempt) && attempt > 0 ? attempt : this.attempt
    this.paused = false
    if (this.running) {
      this.restartRequested = true
      this.restartAttempt = nextAttempt
      return
    }
    this._run(nextAttempt)
  }

  cancel() {
    if (this.canceled) return
    this.canceled = true
    this.paused = false
    this.restartRequested = false
    this.restartAttempt = 0
    if (this.controller) this.controller.abort()
  }

  async _run(attempt = this.attempt) {
    if (this.running || this.paused || this.canceled) return
    this.attempt = attempt
    this.running = true
    const controller = new AbortController()
    this.controller = controller
    try {
      this._assertActive(controller)
      const stat = await this.statFile(this.filePath)
      if (!stat.isFile()) throw new Error('upload file does not exist')
      this.total = stat.size
      this.emit('phase', 'hashing', attempt)
      this.emit('progress', this.uploaded, this.total, attempt)

      const hashes = await this.hashFile(this.filePath, { signal: controller.signal })
      this._assertActive(controller)
      this.emit('phase', 'connecting', attempt)
      const probe = buildProbeRequest(this.remoteName, this.parentId, this.total, hashes.hash)
      const probeRaw = await this.probeRequest(probe, {
        signal: controller.signal,
        expectedAuthEpoch: this.expectedAuthEpoch,
      })
      this._assertActive(controller)
      const session = parseProbeResponse(probeRaw)
      if (!session.ok) throw new Error(`upload probe malformed response (${session.error})`)
      this.fileId = session.fileId
      this.uploaded = 0

      if (session.completed || this.total === 0) {
        this.uploaded = this.total
        this.emit('progress', this.total, this.total, attempt)
        this._assertActive(controller)
        this.emit('finished', this.fileId, this.parentId, attempt)
      } else if (isValidOss(session.oss)) {
        await this._sendOssObject(session.oss, hashes.payloadSha256, controller, attempt)
      } else {
        await this._sendChunks(session.uploadUrl, controller, attempt)
      }
    } catch (err) {
      if (this.canceled) {
        // Cancellation is already authoritative in TransferManager.
      } else if (controller.signal.aborted || (err && err.name === 'AbortError')) {
        if (this.paused && !this.restartRequested) this.emit('paused', attempt)
      } else {
        this.emit('failed', err && err.message ? err.message : String(err), attempt)
      }
    } finally {
      this.running = false
      if (this.controller === controller) this.controller = null
      const shouldRestart = !this.canceled && !this.paused && this.restartRequested
      const nextAttempt = this.restartAttempt || attempt
      this.restartRequested = false
      this.restartAttempt = 0
      if (shouldRestart) setImmediate(() => this._run(nextAttempt))
    }
  }

  async _sendOssObject(oss, payloadSha256, controller, attempt) {
    const request = buildOssPutRequest(oss, this.total, payloadSha256)
    let sent = 0
    let transferring = false
    const progress = new Transform({
      transform: (chunk, _encoding, callback) => {
        if (!controller.signal.aborted && !this.paused && !this.canceled) {
          if (!transferring) {
            transferring = true
            this.emit('phase', 'transferring', attempt)
          }
          sent += chunk.length
          this.uploaded = sent
          this.emit('progress', sent, this.total, attempt)
        }
        callback(null, chunk)
      },
    })
    const body = fs.createReadStream(this.filePath).pipe(progress)
    const res = await this._fetch(request, body, controller)
    this._assertActive(controller)
    if (!res.ok) throw new Error(`HTTP ${res.status}: oss upload failed`)
    this.uploaded = this.total
    this.emit('progress', this.total, this.total, attempt)
    this._assertActive(controller)
    this.emit('finished', this.fileId, this.parentId, attempt)
  }

  async _sendChunks(uploadUrl, controller, attempt) {
    const handle = await this.openFile(this.filePath, 'r')
    try {
      this.emit('phase', 'transferring', attempt)
      while (this.uploaded < this.total) {
        this._assertActive(controller)
        const nextSize = Math.min(this.chunkSize, this.total - this.uploaded)
        const chunk = Buffer.allocUnsafe(nextSize)
        let read = 0
        while (read < nextSize) {
          const result = await handle.read(chunk, read, nextSize - read, this.uploaded + read)
          if (!result || result.bytesRead <= 0) throw new Error('could not read upload chunk')
          read += result.bytesRead
        }
        this._assertActive(controller)
        const request = buildChunkRequest(uploadUrl, this.uploaded, nextSize, this.total)
        const res = await this._fetch(request, chunk, controller)
        this._assertActive(controller)
        if (!res.ok) throw new Error(`HTTP ${res.status}: upload chunk failed`)
        this.uploaded += nextSize
        this.emit('progress', this.uploaded, this.total, attempt)
      }
    } finally {
      await handle.close()
    }
    this._assertActive(controller)
    this.emit('finished', this.fileId, this.parentId, attempt)
  }

  _assertActive(controller) {
    if (this.canceled || this.paused || controller.signal.aborted) throw uploadAbortError()
    if (this.expectedAuthEpoch !== undefined && this.getAuthEpoch &&
        this.getAuthEpoch() !== this.expectedAuthEpoch) {
      const error = new Error('auth session changed')
      error.code = 'auth_session_changed'
      throw error
    }
  }

  _fetch(request, body, controller) {
    const nodeStream = body && typeof body.pipe === 'function'
    const opts = {
      method: request.method,
      headers: request.headers || {},
      body: nodeStream ? Readable.toWeb(body) : body,
      signal: controller.signal,
    }
    if (nodeStream) opts.duplex = 'half'
    return this.transport(request.url, opts)
  }
}

module.exports = {
  UploadJob,
  buildProbeRequest,
  parseProbeResponse,
  calculateUploadHashesAsync,
  buildOssPutRequest,
  buildChunkRequest,
  isValidOss,
}
