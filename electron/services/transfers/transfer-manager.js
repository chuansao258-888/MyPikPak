'use strict'

const { EventEmitter } = require('node:events')
const fs = require('node:fs')
const path = require('node:path')
const { fileURLToPath } = require('node:url')
const crypto = require('node:crypto')
const { DownloadJob } = require('./download-job')
const { UploadJob } = require('./upload-job')

const State = Object.freeze({
  Queued: 'queued',
  Running: 'running',
  Paused: 'paused',
  Finished: 'finished',
  Failed: 'failed',
  Canceled: 'canceled',
})

function safeFileName(name) {
  const trimmed = String(name || '').trim() || 'download'
  return trimmed.replace(/[\\/:*?"<>|]/g, '_')
}

function uniquePath(dirPath, name) {
  const input = path.parse(safeFileName(name))
  const baseName = input.name || input.base
  const suffix = input.ext
  let candidate = path.join(dirPath, input.base)
  let index = 1
  while (fs.existsSync(candidate) || fs.existsSync(`${candidate}.part`)) {
    const nextName = suffix ? `${baseName} (${index})${suffix}` : `${baseName} (${index})`
    candidate = path.join(dirPath, nextName)
    index += 1
  }
  return candidate
}

function localPathFromInput(value) {
  const text = String(value || '')
  try {
    const url = new URL(text)
    if (url.protocol === 'file:') return fileURLToPath(url)
  } catch {
    /* plain path */
  }
  return text
}

class TransferManager extends EventEmitter {
  constructor(options = {}) {
    super()
    this.maxConcurrent = Math.max(1, Number(options.maxConcurrent) || 5)
    this.downloadDirectory = options.downloadDirectory || ''
    this.dataTransport = options.dataTransport || null
    this.requestUploadProbe = options.requestUploadProbe || null
    this.getAuthEpoch = typeof options.getAuthEpoch === 'function' ? options.getAuthEpoch : null
    this.sanitizeError = typeof options.sanitizeError === 'function'
      ? options.sanitizeError
      : () => 'transfer failed'
    this.entries = []
  }

  setMaxConcurrent(value) {
    const next = Math.max(1, Number(value) || 1)
    if (next === this.maxConcurrent) return
    this.maxConcurrent = next
    this.emit('maxConcurrentChanged', next)
    this.pumpQueue()
  }

  setDownloadDirectory(dirPath) {
    this.downloadDirectory = dirPath || ''
  }

  activeCount() {
    return this.entries.filter((entry) => entry.snapshot.state === State.Running).length
  }

  count() {
    return this.entries.length
  }

  indexOf(id) {
    return this.entries.findIndex((entry) => entry.snapshot.id === id)
  }

  snapshotAt(row) {
    const entry = row >= 0 && row < this.entries.length ? this.entries[row] : null
    return entry ? { ...entry.snapshot } : {}
  }

  snapshot(id) {
    const entry = this.entryById(id)
    return entry ? { ...entry.snapshot } : {}
  }

  listSnapshots() {
    return this.entries.map((entry) => ({ ...entry.snapshot }))
  }

  clearFinished() {
    const retained = this.entries.filter((entry) => entry.snapshot.state !== State.Finished)
    const cleared = this.entries.length - retained.length
    if (!cleared) return { cleared: 0 }
    this.entries = retained
    this.emit('entriesReset')
    return { cleared }
  }

  stateName(state) {
    return Object.values(State).includes(state) ? state : 'unknown'
  }

  enqueueDownload(job, name) {
    const entry = this._newEntry(job, name, 'down')
    entry.start = () => job && job.start()
    entry.resume = () => job && job.resume()
    entry.pause = () => job && job.pause()
    entry.cancel = () => job && (job.cancel ? job.cancel() : job.pause())
    const id = this.appendEntry(entry)
    if (job) this._wireJob(job, id)
    this.pumpQueue()
    return id
  }

  enqueueUpload(job, name, options = {}) {
    const entry = this._newEntry(job, name, 'up')
    entry.expectedAuthEpoch = options.expectedAuthEpoch
    entry.start = () => job && job.start()
    entry.resume = () => job && job.resume()
    entry.pause = () => job && job.pause()
    entry.cancel = () => job && (job.cancel ? job.cancel() : job.pause())
    const id = this.appendEntry(entry)
    if (job) this._wireJob(job, id)
    this.pumpQueue()
    return id
  }

  enqueueManual(name) {
    const id = this.appendEntry(this._newEntry(null, name, 'down'))
    this.pumpQueue()
    return id
  }

  downloadUrl(fileId, name, url) {
    if (typeof this.dataTransport !== 'function') return ''
    let parsed
    try {
      parsed = new URL(String(url || ''))
    } catch {
      return ''
    }
    if (!parsed.protocol) return ''
    if (!this.downloadDirectory) return ''
    fs.mkdirSync(this.downloadDirectory, { recursive: true })
    const destPath = uniquePath(this.downloadDirectory, name)
    const job = new DownloadJob(fileId, parsed, destPath, { transport: this.dataTransport })
    return this.enqueueDownload(job, safeFileName(name))
  }

  uploadFile(filePathOrUrl, parentId, options = {}) {
    if (typeof this.dataTransport !== 'function' || typeof this.requestUploadProbe !== 'function') return ''
    const filePath = localPathFromInput(filePathOrUrl)
    let stat
    try {
      stat = fs.statSync(filePath)
    } catch {
      return ''
    }
    if (!stat.isFile()) return ''
    const job = new UploadJob(filePath, parentId, {
      transport: this.dataTransport,
      probeRequest: this.requestUploadProbe,
      expectedAuthEpoch: options.expectedAuthEpoch,
      getAuthEpoch: this.getAuthEpoch,
    })
    return this.enqueueUpload(job, path.basename(filePath), options)
  }

  pause(id) {
    const entry = this.entryById(id)
    if (!entry || this._isTerminal(entry.snapshot.state)) return
    entry.pauseRequested = true
    if (entry.pause) entry.pause()
    this.setState(entry, State.Paused)
    this.pumpQueue()
  }

  resume(id) {
    const entry = this.entryById(id)
    if (!entry || (entry.snapshot.state !== State.Paused && entry.snapshot.state !== State.Failed)) return
    if (!this._entryAuthEpochCurrent(entry)) {
      if (entry.cancel) entry.cancel()
      entry.snapshot.error = ''
      this.setState(entry, State.Canceled)
      return
    }
    entry.pauseRequested = false
    entry.snapshot.error = ''
    this.setState(entry, State.Queued)
    this.pumpQueue()
  }

  cancel(id) {
    const entry = this.entryById(id)
    if (!entry || this._isTerminal(entry.snapshot.state)) return
    entry.pauseRequested = false
    if (entry.cancel) entry.cancel()
    this.setState(entry, State.Canceled)
    this.pumpQueue()
  }

  updateProgress(id, done, total) {
    const entry = this.entryById(id)
    if (!entry || entry.snapshot.state !== State.Running) return
    entry.snapshot.done = done
    entry.snapshot.total = total
    entry.snapshot.progress = total > 0 ? done / total : 0
    const elapsedMs = entry.startedAt ? Date.now() - entry.startedAt : 0
    if (elapsedMs > 0) {
      entry.snapshot.speed = done * 1000 / elapsedMs
      entry.snapshot.eta = entry.snapshot.speed > 0 && total > done
        ? Math.trunc((total - done) / entry.snapshot.speed)
        : -1
    }
    this.emitEntryChanged(entry)
  }

  markFinished(id) {
    const entry = this.entryById(id)
    if (!entry || entry.snapshot.state !== State.Running) return
    entry.snapshot.state = State.Finished
    if (entry.snapshot.total > 0) entry.snapshot.progress = 1
    this.emitEntryChanged(entry)
    this.emit('transferFinished', { id: entry.snapshot.id, direction: entry.snapshot.direction })
    this.emit('activeCountChanged', this.activeCount())
    this.pumpQueue()
  }

  markFailed(id, reason) {
    const entry = this.entryById(id)
    if (!entry || entry.snapshot.state !== State.Running) return
    try {
      entry.snapshot.error = this.sanitizeError(reason || 'transfer failed')
    } catch {
      entry.snapshot.error = 'transfer failed'
    }
    this.setState(entry, State.Failed)
    this.pumpQueue()
  }

  appendEntry(entry) {
    entry.snapshot.id = crypto.randomUUID()
    const row = this.entries.length
    this.emit('entryAboutToBeAdded', row)
    this.entries.push(entry)
    this.emit('entryAdded', row)
    return entry.snapshot.id
  }

  entryById(id) {
    const index = this.indexOf(id)
    return index >= 0 ? this.entries[index] : null
  }

  setState(entry, state) {
    if (!entry || entry.snapshot.state === state) return
    entry.snapshot.state = state
    this.emitEntryChanged(entry)
    this.emit('activeCountChanged', this.activeCount())
  }

  pumpQueue() {
    while (this.activeCount() < this.maxConcurrent) {
      const next = this.entries.find((entry) => entry.snapshot.state === State.Queued)
      if (!next) return
      this.startEntry(next)
    }
  }

  startEntry(entry) {
    if (!entry || entry.snapshot.state !== State.Queued) return
    if (!this._entryAuthEpochCurrent(entry)) {
      if (entry.cancel) entry.cancel()
      this.setState(entry, State.Canceled)
      return
    }
    entry.snapshot.state = State.Running
    if (!entry.startedAt) entry.startedAt = Date.now()
    this.emitEntryChanged(entry)
    this.emit('transferStarted', entry.snapshot.id)
    this.emit('activeCountChanged', this.activeCount())
    if (entry.startedOnce) {
      if (entry.resume) entry.resume()
    } else {
      entry.startedOnce = true
      if (entry.start) entry.start()
    }
  }

  emitEntryChanged(entry) {
    const row = this.indexOf(entry.snapshot.id)
    if (row >= 0) this.emit('entryChanged', row, { ...entry.snapshot })
  }

  _newEntry(job, name, direction) {
    return {
      snapshot: {
        id: '',
        name: name || '',
        direction,
        state: State.Queued,
        done: 0,
        total: 0,
        progress: 0,
        speed: 0,
        eta: -1,
        error: '',
      },
      job,
      start: null,
      resume: null,
      pause: null,
      cancel: null,
      startedOnce: false,
      startedAt: 0,
      pauseRequested: false,
    }
  }

  _wireJob(job, id) {
    job.on('progress', (done, total) => this.updateProgress(id, done, total))
    job.on('finished', () => this.markFinished(id))
    job.on('failed', (reason) => this.markFailed(id, reason))
    job.on('paused', () => {
      const entry = this.entryById(id)
      if (entry && entry.pauseRequested && entry.snapshot.state === State.Running) {
        this.setState(entry, State.Paused)
      }
    })
  }

  _isTerminal(state) {
    return state === State.Finished || state === State.Failed || state === State.Canceled
  }

  cancelUploadsOutsideEpoch(currentEpoch) {
    for (const entry of this.entries) {
      if (!entry || entry.snapshot.direction !== 'up' || entry.expectedAuthEpoch === undefined ||
          entry.expectedAuthEpoch === currentEpoch || entry.snapshot.state === State.Finished ||
          entry.snapshot.state === State.Canceled) continue
      if (entry.cancel) entry.cancel()
      entry.snapshot.error = ''
      this.setState(entry, State.Canceled)
    }
    this.pumpQueue()
  }

  _entryAuthEpochCurrent(entry) {
    return !entry || entry.snapshot.direction !== 'up' || entry.expectedAuthEpoch === undefined ||
      !this.getAuthEpoch || this.getAuthEpoch() === entry.expectedAuthEpoch
  }
}

module.exports = {
  TransferManager,
  State,
  safeFileName,
  uniquePath,
  localPathFromInput,
}
