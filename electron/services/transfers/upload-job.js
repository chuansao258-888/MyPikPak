'use strict'

const { EventEmitter } = require('node:events')
const crypto = require('node:crypto')
const fs = require('node:fs')
const path = require('node:path')
const { Transform } = require('node:stream')
const ec = require('../api/endpoint-config')

const GCID_BLOCK_SIZE = 256 * 1024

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

function calculateUploadHashes(filePath) {
  const stat = fs.statSync(filePath)
  const total = stat.size
  const payload = crypto.createHash('sha256')
  const gcid = crypto.createHash('sha1')
  const fd = fs.openSync(filePath, 'r')
  try {
    const buffer = Buffer.allocUnsafe(GCID_BLOCK_SIZE)
    let offset = 0
    while (offset < total) {
      const read = fs.readSync(fd, buffer, 0, Math.min(GCID_BLOCK_SIZE, total - offset), offset)
      if (read <= 0) break
      const chunk = buffer.subarray(0, read)
      payload.update(chunk)
      if (total <= GCID_BLOCK_SIZE) gcid.update(chunk)
      else gcid.update(crypto.createHash('sha1').update(chunk).digest())
      offset += read
    }
  } finally {
    fs.closeSync(fd)
  }
  return { hash: gcid.digest('hex'), payloadSha256: payload.digest('hex') }
}

function calculateUploadHashesAsync(filePath) {
  const stat = fs.statSync(filePath)
  const total = stat.size
  const payload = crypto.createHash('sha256')
  const gcid = crypto.createHash('sha1')
  return new Promise((resolve, reject) => {
    const stream = fs.createReadStream(filePath, { highWaterMark: GCID_BLOCK_SIZE })
    stream.on('data', (chunk) => {
      payload.update(chunk)
      if (total <= GCID_BLOCK_SIZE) gcid.update(chunk)
      else gcid.update(crypto.createHash('sha1').update(chunk).digest())
    })
    stream.on('error', reject)
    stream.on('end', () => resolve({
      hash: gcid.digest('hex'),
      payloadSha256: payload.digest('hex'),
    }))
  })
}

function calculateGcid(filePath) {
  return calculateUploadHashes(filePath).hash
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
      'Content-Length': String(size),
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
      'Content-Length': String(size),
      'Content-Range': `bytes ${start}-${start + size - 1}/${total}`,
      Accept: 'application/json',
    },
  }
}

async function responseText(res) {
  if (!res) return ''
  if (typeof res.text === 'function') return res.text()
  if (res.body === undefined || res.body === null) return ''
  if (Buffer.isBuffer(res.body)) return res.body.toString('utf8')
  return String(res.body)
}

class UploadJob extends EventEmitter {
  constructor(filePath, parentId, options = {}) {
    super()
    this.filePath = filePath
    this.parentId = parentId || ''
    this.probeEndpoint = options.probeEndpoint || ''
    this.chunkSize = options.chunkSize || (8 * 1024 * 1024)
    this.requestCustomizer = options.requestCustomizer || null
    this.fetchImpl = options.fetchImpl || null
    this.controller = null
    this.paused = false
    this.running = false
    this.uploaded = 0
    this.total = 0
    this.fileId = ''
  }

  setProbeEndpoint(url) {
    this.probeEndpoint = url || ''
  }

  setChunkSize(bytes) {
    if (bytes > 0) this.chunkSize = bytes
  }

  setRequestCustomizer(fn) {
    this.requestCustomizer = fn
  }

  bytesDone() {
    return this.uploaded
  }

  bytesTotal() {
    return this.total
  }

  start(fetchImpl) {
    if (this.running) return
    if (fetchImpl) this.fetchImpl = fetchImpl
    if (!this.fetchImpl && typeof fetch === 'function') this.fetchImpl = fetch
    if (!this.fetchImpl) {
      this.emit('failed', 'network not wired')
      return
    }
    this.paused = false
    this._run()
  }

  pause() {
    if (!this.controller) return
    this.paused = true
    this.controller.abort()
  }

  resume() {
    if (this.running) return
    this.paused = false
    this._run()
  }

  cancel() {
    this.pause()
  }

  async _run() {
    this.running = true
    this.controller = new AbortController()
    try {
      const stat = fs.statSync(this.filePath)
      if (!stat.isFile()) throw new Error('upload file does not exist')
      this.total = stat.size
      this.emit('progress', this.uploaded, this.total)

      const hashes = await calculateUploadHashesAsync(this.filePath)
      const probe = buildProbeRequest(path.basename(this.filePath), this.parentId, this.total, hashes.hash)
      if (this.probeEndpoint) probe.url = this.probeEndpoint
      this._customize(probe)
      const probeRes = await this._fetch(probe, probe.body)
      const probeRaw = await responseText(probeRes)
      if (!probeRes.ok) throw new Error(`HTTP ${probeRes.status}: upload probe failed`)
      const session = parseProbeResponse(probeRaw)
      if (!session.ok) throw new Error(`upload probe malformed response (${session.error})`)
      this.fileId = session.fileId
      this.uploaded = 0

      if (session.completed || this.total === 0) {
        this.uploaded = this.total
        this.emit('progress', this.total, this.total)
        this.emit('finished', this.fileId, this.parentId)
      } else if (isValidOss(session.oss)) {
        await this._sendOssObject(session.oss, hashes.payloadSha256)
      } else {
        await this._sendChunks(session.uploadUrl)
      }
    } catch (err) {
      if (this.paused || (err && err.name === 'AbortError')) this.emit('paused')
      else this.emit('failed', err && err.message ? err.message : String(err))
    } finally {
      this.running = false
      this.controller = null
    }
  }

  async _sendOssObject(oss, payloadSha256) {
    const request = buildOssPutRequest(oss, this.total, payloadSha256)
    let sent = 0
    const progress = new Transform({
      transform: (chunk, _encoding, callback) => {
        sent += chunk.length
        this.uploaded = sent
        this.emit('progress', sent, this.total)
        callback(null, chunk)
      },
    })
    const body = fs.createReadStream(this.filePath).pipe(progress)
    const res = await this._fetch(request, body)
    if (!res.ok) throw new Error(`HTTP ${res.status}: oss upload failed`)
    this.uploaded = this.total
    this.emit('progress', this.total, this.total)
    this.emit('finished', this.fileId, this.parentId)
  }

  async _sendChunks(uploadUrl) {
    const fd = fs.openSync(this.filePath, 'r')
    try {
      while (this.uploaded < this.total) {
        const nextSize = Math.min(this.chunkSize, this.total - this.uploaded)
        const chunk = Buffer.allocUnsafe(nextSize)
        const read = fs.readSync(fd, chunk, 0, nextSize, this.uploaded)
        if (read !== nextSize) throw new Error('could not read upload chunk')
        const request = buildChunkRequest(uploadUrl, this.uploaded, read, this.total)
        this._customize(request)
        const res = await this._fetch(request, chunk)
        if (!res.ok) throw new Error(`HTTP ${res.status}: upload chunk failed`)
        this.uploaded += read
        this.emit('progress', this.uploaded, this.total)
      }
    } finally {
      fs.closeSync(fd)
    }
    this.emit('finished', this.fileId, this.parentId)
  }

  _customize(request) {
    if (this.requestCustomizer) this.requestCustomizer(request)
  }

  _fetch(request, body) {
    const opts = {
      method: request.method,
      headers: request.headers || {},
      body,
      signal: this.controller.signal,
    }
    if (body && typeof body.pipe === 'function') opts.duplex = 'half'
    return this.fetchImpl(request.url, opts)
  }
}

module.exports = {
  UploadJob,
  GCID_BLOCK_SIZE,
  buildProbeRequest,
  parseProbeResponse,
  calculateUploadHashes,
  calculateUploadHashesAsync,
  calculateGcid,
  buildOssPutRequest,
  buildChunkRequest,
  isValidOss,
}
