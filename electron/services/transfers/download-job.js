'use strict'

const { EventEmitter } = require('node:events')
const fs = require('node:fs')
const path = require('node:path')
const ec = require('../api/endpoint-config')

function isCdnShard(label) {
  return label.startsWith('dl-a10b-') || label.startsWith('dl-z01a-')
}

function addUniqueUrl(urls, seen, url) {
  const key = url.toString()
  if (seen.has(key)) return
  seen.add(key)
  urls.push(url)
}

function buildFailoverUrls(urlLike) {
  const original = new URL(String(urlLike))
  const urls = []
  const seen = new Set()
  addUniqueUrl(urls, seen, original)

  const firstLabel = original.hostname.split('.')[0] || ''
  if (!isCdnShard(firstLabel)) return urls

  for (const shard of ec.cdnShards()) {
    for (const domain of ec.backupDomains()) {
      const candidate = new URL(original.toString())
      candidate.hostname = `${shard}.${domain}`
      addUniqueUrl(urls, seen, candidate)
    }
  }
  return urls
}

function headerValue(headers, name) {
  if (!headers) return ''
  if (typeof headers.get === 'function') return headers.get(name) || headers.get(name.toLowerCase()) || ''
  return headers[name] || headers[name.toLowerCase()] || ''
}

function parseContentRange(value) {
  const match = String(value || '').match(/^bytes\s+(\d+)-(\d+)\/(\d+)$/i)
  if (!match) return null
  const start = Number(match[1])
  const end = Number(match[2])
  const total = Number(match[3])
  if (![start, end, total].every(Number.isSafeInteger) || start > end || end >= total) return null
  return { start, end, total }
}

function parseUnsatisfiedTotal(value) {
  const match = String(value || '').match(/^bytes\s+\*\/(\d+)$/i)
  if (!match) return 0
  const total = Number(match[1])
  return Number.isSafeInteger(total) && total >= 0 ? total : 0
}

function abortError() {
  const error = new Error('aborted')
  error.name = 'AbortError'
  return error
}

async function * bodyChunks(body) {
  if (!body) return
  if (typeof body[Symbol.asyncIterator] === 'function') {
    for await (const chunk of body) yield bodyChunk(chunk)
    return
  }
  if (typeof body.getReader === 'function') {
    const reader = body.getReader()
    try {
      while (true) {
        const { done, value } = await reader.read()
        if (done) return
        yield bodyChunk(value)
      }
    } finally {
      if (typeof reader.releaseLock === 'function') reader.releaseLock()
    }
  }
  if (typeof body[Symbol.iterator] === 'function' && !Buffer.isBuffer(body) && typeof body !== 'string') {
    for (const chunk of body) yield bodyChunk(chunk)
    return
  }
  yield Buffer.from(body)
}

function bodyChunk(value) {
  if (Buffer.isBuffer(value) || ArrayBuffer.isView(value)) return value
  if (value instanceof ArrayBuffer) return new Uint8Array(value)
  return Buffer.from(value)
}

// Expiry gets one re-signing attempt first, because rotating hosts with a dead
// signature is pointless. Once that refresh has happened the signature is valid
// again, so ordinary CDN failover is allowed to continue from there.
function expiredLinkError(status) {
  const error = new Error(`HTTP ${status}`)
  error.urlExpired = true
  return error
}

// Deliberately fixed text: a resolver error must never carry a signed URL or
// provider payload into the transfer record or a log line.
function refreshFailedError(cause) {
  const error = new Error('download link could not be refreshed')
  error.noFailover = true
  if (cause && cause.code) error.code = cause.code
  return error
}

function localIoError(error) {
  const value = error instanceof Error ? error : new Error(String(error))
  value.noFailover = true
  return value
}

class DownloadJob extends EventEmitter {
  constructor(fileId, url, destPath, options = {}) {
    super()
    this.fileId = fileId || ''
    this.url = new URL(String(url))
    this.destPath = destPath
    this.stagingPath = options.stagingPath || destPath
    this.finalPath = options.finalPath || ''
    this.transport = options.transport || null
    this.rateLimiter = options.rateLimiter || null
    this.openFile = typeof options.openFile === 'function' ? options.openFile : fs.promises.open.bind(fs.promises)
    this.makeDirectory = typeof options.makeDirectory === 'function'
      ? options.makeDirectory
      : fs.promises.mkdir.bind(fs.promises)
    this.truncateFile = typeof options.truncateFile === 'function'
      ? options.truncateFile
      : fs.promises.truncate.bind(fs.promises)
    this.renameFile = typeof options.renameFile === 'function'
      ? options.renameFile
      : fs.renameSync.bind(fs)
    // PikPak direct links are time limited. Without a resolver the job can only
    // ever reuse the URL it was constructed with, which is why a paused or
    // retried download used to die on an expired link.
    this.resolveUrl = typeof options.resolveUrl === 'function' ? options.resolveUrl : null
    // -1, not 0: `start()` normalises a missing attempt to 0, so a 0 sentinel
    // would read as "already used" and disable refreshing entirely.
    this.expiredRetryAttempt = -1
    this.refreshedAttempt = -1
    // The caller resolved this link immediately before queueing, so the first
    // connection reuses it. Everything afterwards -- a resume, a retry, an
    // expiry -- may be running long after that signature was minted.
    this.linkIsFresh = true
    this.failoverUrls = buildFailoverUrls(this.url)
    this.failoverIndex = 0
    this.resumeOffset = 0
    this.done = 0
    this.total = 0
    this.controller = null
    this.paused = false
    this.canceled = false
    this.running = false
    this.restartRequested = false
    this.restartAttempt = 0
    this.attempt = 0
  }

  partPath() {
    return `${this.destPath}.part`
  }

  bytesDone() {
    return this.done
  }

  bytesTotal() {
    return this.total
  }

  buildResumeRequest() {
    const headers = { Accept: '*/*' }
    const existing = this.existingPartSize()
    if (existing > 0) headers.Range = `bytes=${existing}-`
    return { url: this.url.toString(), method: 'GET', headers }
  }

  existingPartSize() {
    try {
      return fs.statSync(this.partPath()).size
    } catch {
      return 0
    }
  }

  start(transport, attempt) {
    if (this.running) return
    if (transport) this.transport = transport
    this.attempt = Number.isInteger(attempt) && attempt > 0 ? attempt : 0
    if (typeof this.transport !== 'function') {
      this.emit('failed', 'network not wired', this.attempt)
      return
    }
    this.canceled = false
    this.paused = false
    this.restartRequested = false
    this.restartAttempt = 0
    this._startCurrentRequest(this.attempt)
  }

  pause() {
    if (this.canceled || this.paused) return
    this.paused = true
    this.restartRequested = false
    if (this.controller) this.controller.abort()
  }

  resume(attempt) {
    if (this.canceled || typeof this.transport !== 'function') return
    const nextAttempt = Number.isInteger(attempt) && attempt > 0 ? attempt : this.attempt
    this.paused = false
    if (this.running) {
      this.restartRequested = true
      this.restartAttempt = nextAttempt
      return
    }
    this._startCurrentRequest(nextAttempt)
  }

  cancel() {
    if (this.canceled) return
    this.canceled = true
    this.paused = false
    this.restartRequested = false
    this.restartAttempt = 0
    if (this.controller) this.controller.abort()
  }

  async _startCurrentRequest(attempt = this.attempt) {
    if (this.running || this.paused || this.canceled) return
    this.attempt = attempt
    this.running = true
    const controller = new AbortController()
    this.controller = controller
    let handle = null
    let retry = false
    let completed = false
    let failure = null
    try {
      await this.makeDirectory(path.dirname(this.destPath), { recursive: true })
      await this._refreshUrl(attempt)
      if (controller.signal.aborted || this.paused || this.canceled) throw abortError()
      this.resumeOffset = this.existingPartSize()
      this.done = this.resumeOffset
      const request = this.buildResumeRequest()
      this.emit('phase', 'connecting', attempt)
      const res = await this.transport(request.url, {
        method: 'GET',
        headers: request.headers,
        signal: controller.signal,
      })

      if (controller.signal.aborted || this.paused || this.canceled) throw abortError()
      if (res.status === 416) {
        const total = parseUnsatisfiedTotal(headerValue(res.headers, 'content-range'))
        if (total > 0 && this.resumeOffset === total) {
          this.total = total
          this.done = total
          this.emit('progress', total, total, attempt)
          await this._finalizePartFile()
          completed = true
        } else {
          throw new Error('download range not satisfiable')
        }
      } else {
        if (res.status === 403 || res.status === 410) throw expiredLinkError(res.status)
        if (res.status >= 500) throw new Error(`HTTP ${res.status}`)
        if (!res.ok) throw new Error(`HTTP ${res.status}`)
        if (res.status !== 200 && res.status !== 206) throw new Error(`unsupported download status ${res.status}`)

        if (this.resumeOffset > 0 && res.status === 200) {
          await this.truncateFile(this.partPath(), 0)
          this.resumeOffset = 0
          this.done = 0
        }

        const length = Number(headerValue(res.headers, 'content-length')) || 0
        let expectedResponseBytes = length
        if (res.status === 206) {
          const range = parseContentRange(headerValue(res.headers, 'content-range'))
          if (!range || range.start !== this.resumeOffset) {
            throw new Error('download invalid Content-Range')
          }
          expectedResponseBytes = range.end - range.start + 1
          if (length > 0 && length !== expectedResponseBytes) {
            throw new Error('download Content-Length does not match Content-Range')
          }
          if (this.total > 0 && this.total !== range.total) {
            throw new Error('download total changed during resume')
          }
          this.total = range.total
        } else {
          this.total = length > 0 ? length : 0
        }

        handle = await this._openPartFile()
        this.emit('progress', this.done, this.total, attempt)

        let received = 0
        let transferring = false
        for await (const chunk of bodyChunks(res.body)) {
          if (controller.signal.aborted || this.paused || this.canceled) throw abortError()
          if (!chunk.length) continue
          if (!transferring) {
            transferring = true
            this.emit('phase', 'transferring', attempt)
          }
          await this._writeAll(handle, chunk, this.done)
          received += chunk.length
          this.done += chunk.length
          if (this.rateLimiter && this.rateLimiter.rate !== 'none') {
            await this.rateLimiter.acquire(chunk.length, controller.signal)
          }
          if (controller.signal.aborted || this.paused || this.canceled) throw abortError()
          this.emit('progress', this.done, this.total, attempt)
        }

        if (controller.signal.aborted || this.paused || this.canceled) throw abortError()
        if (expectedResponseBytes > 0 && received !== expectedResponseBytes) {
          throw new Error(`download incomplete: expected ${expectedResponseBytes} bytes, received ${received}`)
        }
        if (this.total > 0 && this.done !== this.total) {
          throw new Error(`download incomplete: expected total ${this.total} bytes, received ${this.done}`)
        }
        let partStat
        try {
          partStat = await handle.stat()
        } catch (error) {
          throw localIoError(error)
        }
        if (controller.signal.aborted || this.paused || this.canceled) throw abortError()
        if (!partStat || partStat.size !== this.done) {
          throw localIoError(new Error('download part size does not match confirmed bytes'))
        }
        try {
          await handle.close()
        } catch (error) {
          throw localIoError(error)
        }
        handle = null
        if (controller.signal.aborted || this.paused || this.canceled) throw abortError()
        await this._finalizePartFile()
        completed = true
      }
    } catch (err) {
      failure = err
    } finally {
      if (handle) {
        try {
          await handle.close()
        } catch (error) {
          if (!failure) failure = localIoError(error)
        }
      }
      this.running = false
      if (this.controller === controller) this.controller = null
    }

    if (failure) {
      if (this.canceled) {
        // Cancellation is already authoritative in TransferManager.
      } else if (controller.signal.aborted || (failure && failure.name === 'AbortError')) {
        if (this.paused && !this.restartRequested) this.emit('paused', attempt)
      } else if (failure.urlExpired && this._claimExpiredRetry(attempt)) {
        // The next pass re-resolves the link before connecting, so one retry is
        // enough; a second expiry on the same attempt is a real failure.
        retry = true
        this.emit('phase', 'retrying', attempt)
      } else if (!failure.noFailover && this._rotateFailover()) {
        retry = true
        this.emit('phase', 'retrying', attempt)
      } else {
        this.emit('failed', failure && failure.message ? failure.message : String(failure), attempt)
      }
    } else if (completed && !this.canceled) {
      this.emit('finished', this.destPath, attempt)
    }

    const shouldRestart = !this.canceled && !this.paused && (retry || this.restartRequested)
    const nextAttempt = this.restartAttempt || attempt
    this.restartRequested = false
    this.restartAttempt = 0
    if (shouldRestart) setImmediate(() => this._startCurrentRequest(nextAttempt))
  }

  async _openPartFile() {
    try {
      return await this.openFile(this.partPath(), 'r+')
    } catch (error) {
      if (!error || error.code !== 'ENOENT') throw localIoError(error)
      try {
        return await this.openFile(this.partPath(), 'w+')
      } catch (createError) {
        throw localIoError(createError)
      }
    }
  }

  async _writeAll(handle, chunk, position) {
    let written = 0
    while (written < chunk.length) {
      let result
      try {
        result = await handle.write(chunk, written, chunk.length - written, position + written)
      } catch (error) {
        throw localIoError(error)
      }
      const bytesWritten = result && Number(result.bytesWritten)
      if (!Number.isSafeInteger(bytesWritten) || bytesWritten <= 0) {
        throw localIoError(new Error('download FileHandle write returned zero bytes'))
      }
      written += bytesWritten
    }
  }

  // Re-resolve the signed link. Failure here is never worth trying CDN
  // failover for: every candidate carries the same expired signature.
  async _refreshUrl(attempt) {
    if (!this.resolveUrl || !this.fileId) return false
    if (this.linkIsFresh) {
      this.linkIsFresh = false
      return false
    }
    // At most one re-signing per attempt. Refreshing every round would reset
    // the failover cursor each time and retry the same host forever.
    if (this.refreshedAttempt === attempt) return false
    this.refreshedAttempt = attempt
    let next
    try {
      next = await this.resolveUrl(this.fileId)
    } catch (error) {
      throw refreshFailedError(error)
    }
    let parsed
    try {
      parsed = new URL(String(next || ''))
    } catch {
      throw refreshFailedError(new Error('resolver returned no usable link'))
    }
    this.url = parsed
    this.failoverUrls = buildFailoverUrls(parsed)
    this.failoverIndex = 0
    return true
  }

  _claimExpiredRetry(attempt) {
    if (!this.resolveUrl || !this.fileId) return false
    if (this.expiredRetryAttempt === attempt) return false
    this.expiredRetryAttempt = attempt
    return true
  }

  _rotateFailover() {
    if (this.failoverIndex + 1 >= this.failoverUrls.length) return false
    this.failoverIndex += 1
    this.url = this.failoverUrls[this.failoverIndex]
    return true
  }

  async _finalizePartFile() {
    if (fs.existsSync(this.destPath)) {
      const error = new Error('download destination already exists')
      error.noFailover = true
      throw error
    }
    try {
      await this.renameFile(this.partPath(), this.destPath)
    } catch (error) {
      throw localIoError(error)
    }
  }
}

module.exports = { DownloadJob, buildFailoverUrls }
