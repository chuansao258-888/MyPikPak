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

function parseTotalFromContentRange(value) {
  const m = String(value || '').match(/\/(\d+)$/)
  return m ? Number(m[1]) : 0
}

async function * bodyChunks(body) {
  if (!body) return
  if (typeof body[Symbol.asyncIterator] === 'function') {
    for await (const chunk of body) yield Buffer.from(chunk)
    return
  }
  if (typeof body[Symbol.iterator] === 'function' && !Buffer.isBuffer(body) && typeof body !== 'string') {
    for (const chunk of body) yield Buffer.from(chunk)
    return
  }
  yield Buffer.from(body)
}

class DownloadJob extends EventEmitter {
  constructor(fileId, url, destPath, options = {}) {
    super()
    this.fileId = fileId || ''
    this.url = new URL(String(url))
    this.destPath = destPath
    this.fetchImpl = options.fetchImpl || null
    this.failoverUrls = buildFailoverUrls(this.url)
    this.failoverIndex = 0
    this.resumeOffset = 0
    this.done = 0
    this.total = 0
    this.controller = null
    this.paused = false
    this.running = false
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

  start(fetchImpl) {
    if (this.running) return
    if (fetchImpl) this.fetchImpl = fetchImpl
    if (!this.fetchImpl && typeof fetch === 'function') this.fetchImpl = fetch
    if (!this.fetchImpl) {
      this.emit('failed', 'network not wired')
      return
    }
    this.paused = false
    this._startCurrentRequest()
  }

  pause() {
    if (!this.controller) return
    this.paused = true
    this.controller.abort()
  }

  resume() {
    if (this.running || !this.fetchImpl) return
    this.paused = false
    this._startCurrentRequest()
  }

  cancel() {
    this.pause()
  }

  async _startCurrentRequest() {
    this.running = true
    this.controller = new AbortController()
    let fd = null
    try {
      fs.mkdirSync(path.dirname(this.destPath), { recursive: true })
      this.resumeOffset = this.existingPartSize()
      this.done = this.resumeOffset
      const request = this.buildResumeRequest()
      const res = await this.fetchImpl(request.url, {
        method: 'GET',
        headers: request.headers,
        signal: this.controller.signal,
      })

      if (this.paused) return
      if ((res.status >= 500 || !res.ok) && res.status >= 500 && this._rotateFailover()) return
      if (!res.ok) throw new Error(`HTTP ${res.status}`)

      fd = fs.openSync(this.partPath(), 'a')
      if (this.resumeOffset > 0 && res.status === 200) {
        fs.closeSync(fd)
        fd = null
        fs.truncateSync(this.partPath(), 0)
        this.resumeOffset = 0
        this.done = 0
        fd = fs.openSync(this.partPath(), 'a')
      }

      const rangeTotal = parseTotalFromContentRange(headerValue(res.headers, 'content-range'))
      const length = Number(headerValue(res.headers, 'content-length')) || 0
      this.total = rangeTotal || (length > 0 ? this.resumeOffset + length : this.total)
      this.emit('progress', this.done, this.total)

      for await (const chunk of bodyChunks(res.body)) {
        if (this.paused) break
        if (!chunk.length) continue
        fs.writeSync(fd, chunk)
        this.done += chunk.length
        this.emit('progress', this.done, this.total)
      }
      fs.closeSync(fd)
      fd = null

      if (this.paused) {
        this.emit('paused')
        return
      }
      this._finalizePartFile()
      this.emit('finished', this.destPath)
    } catch (err) {
      if (this.paused || (err && err.name === 'AbortError')) {
        this.emit('paused')
      } else if (this._rotateFailover()) {
        return
      } else {
        this.emit('failed', err && err.message ? err.message : String(err))
      }
    } finally {
      if (fd !== null) fs.closeSync(fd)
      this.running = false
      this.controller = null
    }
  }

  _rotateFailover() {
    if (this.failoverIndex + 1 >= this.failoverUrls.length) return false
    this.failoverIndex += 1
    this.url = this.failoverUrls[this.failoverIndex]
    setImmediate(() => this._startCurrentRequest())
    return true
  }

  _finalizePartFile() {
    if (fs.existsSync(this.destPath)) fs.rmSync(this.destPath)
    fs.renameSync(this.partPath(), this.destPath)
  }
}

module.exports = { DownloadJob, buildFailoverUrls }
