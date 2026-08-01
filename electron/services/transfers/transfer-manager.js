'use strict'

const { EventEmitter } = require('node:events')
const fs = require('node:fs')
const path = require('node:path')
const { fileURLToPath } = require('node:url')
const crypto = require('node:crypto')
const { DownloadJob } = require('./download-job')
const { UploadJob } = require('./upload-job')
const { SpeedSampler } = require('./speed-sampler')
const { normalizeDownloadConcurrency } = require('./transfer-policy')

const State = Object.freeze({
  Queued: 'queued',
  Running: 'running',
  Paused: 'paused',
  Finished: 'finished',
  Failed: 'failed',
  Canceled: 'canceled',
})

const Phase = Object.freeze({
  Queued: 'queued',
  Preparing: 'preparing',
  Hashing: 'hashing',
  Connecting: 'connecting',
  Transferring: 'transferring',
  Paused: 'paused',
  Retrying: 'retrying',
  Completed: 'completed',
  Failed: 'failed',
  Canceled: 'canceled',
})

const PHASE_TRANSITIONS = Object.freeze({
  [Phase.Preparing]: new Set([Phase.Hashing, Phase.Connecting]),
  [Phase.Hashing]: new Set([Phase.Connecting]),
  [Phase.Connecting]: new Set([Phase.Transferring, Phase.Retrying]),
  [Phase.Transferring]: new Set([Phase.Retrying]),
  [Phase.Retrying]: new Set([Phase.Connecting]),
})

function safeFileName(name) {
  const trimmed = String(name || '').trim() || 'download'
  return trimmed.replace(/[\\/:*?"<>|]/g, '_')
}

function uniquePath(dirPath, name, reservedPaths = new Set()) {
  const input = path.parse(safeFileName(name))
  const baseName = input.name || input.base
  const suffix = input.ext
  let candidate = path.join(dirPath, input.base)
  let index = 1
  while (reservedPaths.has(candidate) || fs.existsSync(candidate) || fs.existsSync(`${candidate}.part`)) {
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
    this.downloadConcurrency = normalizeDownloadConcurrency(options.downloadConcurrency)
    this.downloadDirectory = options.downloadDirectory || ''
    this.dataTransport = options.dataTransport || null
    this.requestUploadProbe = options.requestUploadProbe || null
    this.resolveDownloadUrl = typeof options.resolveDownloadUrl === 'function'
      ? options.resolveDownloadUrl
      : null
    this.getAuthEpoch = typeof options.getAuthEpoch === 'function' ? options.getAuthEpoch : null
    this.sanitizeError = typeof options.sanitizeError === 'function'
      ? options.sanitizeError
      : () => 'transfer failed'
    this.clock = typeof options.clock === 'function' ? options.clock : undefined
    this.schedule = typeof options.setTimeout === 'function' ? options.setTimeout : setTimeout
    this.cancelSchedule = typeof options.clearTimeout === 'function' ? options.clearTimeout : clearTimeout
    this.progressIntervalMs = Math.max(1, Number(options.progressIntervalMs) || 100)
    this.removeQuiesceTimeoutMs = Math.max(1, Number(options.removeQuiesceTimeoutMs) || 5000)
    this.unlinkFile = typeof options.unlinkFile === 'function' ? options.unlinkFile : fs.unlinkSync
    this.revision = 0
    this.pendingProgress = new Map()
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

  setDownloadConcurrency(value) {
    const next = normalizeDownloadConcurrency(value)
    if (next === this.downloadConcurrency) return next
    this.downloadConcurrency = next
    this.emit('downloadConcurrencyChanged', next)
    this.pumpQueue()
    return next
  }

  activeCount() {
    return this.entries.filter((entry) => entry.snapshot.state === State.Running).length
  }

  activeDownloadCount() {
    return this.entries.filter((entry) =>
      entry.snapshot.state === State.Running && entry.snapshot.direction === 'down').length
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

  snapshotEnvelope() {
    return { kind: 'snapshot', revision: this.revision, entries: this.listSnapshots() }
  }

  clearFinished() {
    const removedIds = this.entries
      .filter((entry) => entry.snapshot.state === State.Finished)
      .map((entry) => entry.snapshot.id)
    const retained = this.entries.filter((entry) => entry.snapshot.state !== State.Finished)
    const cleared = this.entries.length - retained.length
    if (!cleared) return { cleared: 0 }
    for (const id of removedIds) this._cancelPendingProgress(id)
    this.entries = retained
    this.emit('entriesReset')
    this._publishDelta([], removedIds)
    return { cleared }
  }

  stateName(state) {
    return Object.values(State).includes(state) ? state : 'unknown'
  }

  enqueueDownload(job, name) {
    const entry = this._newEntry(job, name, 'down')
    // Main-only. The DownloadJob that owns the write is the sole source for
    // this path; callers cannot supply a competing target through options.
    entry.destPath = String((job && job.destPath) || '')
    entry.start = (attempt) => job && job.start(undefined, attempt)
    entry.resume = (attempt) => job && job.resume(attempt)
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
    entry.start = (attempt) => job && job.start(attempt)
    entry.resume = (attempt) => job && job.resume(attempt)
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
    const reservedPaths = new Set(this.entries
      .filter((entry) => entry && entry.snapshot.direction === 'down')
      .map((entry) => String(entry.destPath || ''))
      .filter(Boolean))
    const destPath = uniquePath(this.downloadDirectory, name, reservedPaths)
    const job = new DownloadJob(fileId, parsed, destPath, {
      transport: this.dataTransport,
      resolveUrl: this.resolveDownloadUrl,
    })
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
    if (!entry || entry.removing || this._isTerminal(entry.snapshot.state)) return
    entry.pauseRequested = true
    if (entry.pause) entry.pause()
    this.setLifecycle(entry, State.Paused, Phase.Paused)
    this.pumpQueue()
  }

  resume(id) {
    const entry = this.entryById(id)
    if (!entry || entry.removing || (entry.snapshot.state !== State.Paused && entry.snapshot.state !== State.Failed)) return
    if (!this._entryAuthEpochCurrent(entry)) {
      if (entry.cancel) entry.cancel()
      entry.snapshot.error = ''
      this.setLifecycle(entry, State.Canceled, Phase.Canceled)
      return
    }
    entry.pauseRequested = false
    entry.snapshot.error = ''
    this.setLifecycle(entry, State.Queued, Phase.Queued)
    this.pumpQueue()
  }

  cancel(id) {
    const entry = this.entryById(id)
    if (!entry || entry.removing || this._isTerminal(entry.snapshot.state)) return
    entry.pauseRequested = false
    if (entry.cancel) entry.cancel()
    this.setLifecycle(entry, State.Canceled, Phase.Canceled)
    this.pumpQueue()
  }

  updatePhase(id, phase, attempt) {
    const entry = this.entryById(id)
    if (!entry || entry.snapshot.state !== State.Running || !this._attemptMatches(entry, attempt)) return false
    if (entry.snapshot.phase === phase) return true
    const allowed = PHASE_TRANSITIONS[entry.snapshot.phase]
    if (!allowed || !allowed.has(phase)) return false
    entry.snapshot.phase = phase
    entry.sampler.reset()
    entry.snapshot.speed = 0
    entry.snapshot.eta = -1
    this.emitEntryChanged(entry)
    return true
  }

  updateProgress(id, done, total, attempt) {
    const entry = this.entryById(id)
    if (!entry || entry.snapshot.state !== State.Running || !this._attemptMatches(entry, attempt)) return
    const nextDone = Math.max(0, Number(done) || 0)
    const nextTotal = Math.max(0, Number(total) || 0)
    const previousDone = entry.snapshot.done
    entry.snapshot.done = nextDone
    entry.snapshot.total = nextTotal
    entry.snapshot.progress = nextTotal > 0 ? Math.min(1, nextDone / nextTotal) : 0
    if (entry.snapshot.phase === Phase.Transferring) {
      if (nextDone < previousDone) entry.sampler.reset()
      entry.snapshot.speed = entry.sampler.sample(nextDone)
      entry.snapshot.eta = entry.snapshot.speed > 0 && nextTotal > nextDone
        ? Math.trunc((nextTotal - nextDone) / entry.snapshot.speed)
        : -1
    } else {
      entry.sampler.reset()
      entry.snapshot.speed = 0
      entry.snapshot.eta = -1
    }
    this.emitEntryChanged(entry, { coalesce: true })
  }

  markFinished(id, attempt) {
    const entry = this.entryById(id)
    if (!entry || entry.snapshot.state !== State.Running || !this._attemptMatches(entry, attempt)) return
    entry.snapshot.state = State.Finished
    entry.snapshot.phase = Phase.Completed
    entry.sampler.reset()
    entry.snapshot.speed = 0
    entry.snapshot.eta = -1
    if (entry.snapshot.total > 0) entry.snapshot.progress = 1
    this.emitEntryChanged(entry)
    this.emit('transferFinished', { id: entry.snapshot.id, direction: entry.snapshot.direction })
    this.emit('activeCountChanged', this.activeCount())
    this.pumpQueue()
  }

  markFailed(id, reason, attempt) {
    const entry = this.entryById(id)
    if (!entry || entry.snapshot.state !== State.Running || !this._attemptMatches(entry, attempt)) return
    try {
      entry.snapshot.error = this.sanitizeError(reason || 'transfer failed')
    } catch {
      entry.snapshot.error = 'transfer failed'
    }
    this.setLifecycle(entry, State.Failed, Phase.Failed)
    this.pumpQueue()
  }

  appendEntry(entry) {
    entry.snapshot.id = crypto.randomUUID()
    const row = this.entries.length
    this.emit('entryAboutToBeAdded', row)
    this.entries.push(entry)
    this.emit('entryAdded', row)
    this._publishDelta([{ ...entry.snapshot }], [])
    return entry.snapshot.id
  }

  entryById(id) {
    const index = this.indexOf(id)
    return index >= 0 ? this.entries[index] : null
  }

  setLifecycle(entry, state, phase) {
    if (!entry || (entry.snapshot.state === state && entry.snapshot.phase === phase)) return
    const stateChanged = entry.snapshot.state !== state
    entry.snapshot.state = state
    entry.snapshot.phase = phase
    if (phase !== Phase.Transferring) {
      entry.sampler.reset()
      entry.snapshot.speed = 0
      entry.snapshot.eta = -1
    }
    this.emitEntryChanged(entry)
    if (stateChanged) this.emit('activeCountChanged', this.activeCount())
  }

  pumpQueue() {
    while (this.activeCount() < this.maxConcurrent) {
      const next = this.entries.find((entry) => this._canStart(entry))
      if (!next) return
      this.startEntry(next)
    }
  }

  startEntry(entry) {
    if (!entry || entry.snapshot.state !== State.Queued) return
    if (!this._entryAuthEpochCurrent(entry)) {
      if (entry.cancel) entry.cancel()
      this.setLifecycle(entry, State.Canceled, Phase.Canceled)
      return
    }
    entry.attempt += 1
    entry.snapshot.state = State.Running
    entry.snapshot.phase = Phase.Preparing
    entry.sampler.reset()
    entry.snapshot.speed = 0
    entry.snapshot.eta = -1
    this.emitEntryChanged(entry)
    this.emit('transferStarted', entry.snapshot.id)
    this.emit('activeCountChanged', this.activeCount())
    if (entry.startedOnce) {
      if (entry.resume) entry.resume(entry.attempt)
    } else {
      entry.startedOnce = true
      if (entry.start) entry.start(entry.attempt)
    }
  }

  emitEntryChanged(entry, options = {}) {
    const row = this.indexOf(entry.snapshot.id)
    if (row < 0) return
    const snapshot = { ...entry.snapshot }
    this.emit('entryChanged', row, snapshot)
    if (options.coalesce) this._queueProgress(snapshot)
    else {
      this._cancelPendingProgress(snapshot.id)
      this._publishDelta([snapshot], [])
    }
  }

  _newEntry(job, name, direction) {
    return {
      snapshot: {
        id: '',
        name: name || '',
        direction,
        state: State.Queued,
        phase: Phase.Queued,
        done: 0,
        total: 0,
        progress: 0,
        speed: 0,
        eta: -1,
        error: '',
      },
      sampler: new SpeedSampler({ clock: this.clock }),
      job,
      start: null,
      resume: null,
      pause: null,
      cancel: null,
      startedOnce: false,
      attempt: 0,
      pauseRequested: false,
      destPath: '',
      removing: false,
    }
  }

  // Deleting a record is not the same as cancelling it. Cancel keeps the row so
  // the user can see what happened; remove takes the row away and may delete the
  // file it produced. Removal therefore has to wait for the job to actually stop
  // writing before it unlinks anything, otherwise the abort is still in flight
  // and either the unlink fails or the file gets rewritten afterwards.
  async removeEntry(id, options = {}) {
    const entry = this.entryById(id)
    if (!entry) return { removed: false, reason: 'not_found' }
    if (entry.removing) return { removed: false, reason: 'in_progress' }
    entry.removing = true
    try {
      if (!this._isTerminal(entry.snapshot.state)) {
        // `cancel()` intentionally frees a visible slot straight away for the
        // normal cancel action. Record removal must not: this job can still
        // own an open writer until its asynchronous finally has completed.
        entry.pauseRequested = false
        if (entry.cancel) entry.cancel()
      }
      const idle = await this._awaitJobIdle(entry)
      if (!idle) {
        // Keep both the entry and its concurrency slot until the writer has
        // really stopped. Dropping the row here would create an untracked job
        // and let the queue exceed its configured limit.
        return { removed: false, reason: 'transfer did not stop in time' }
      }
      const result = { removed: true, localFileDeleted: false, localFileError: '' }
      // Uploads own a file the user chose; removing the record must never touch it.
      const eligible = options.deleteLocalFile === true && entry.snapshot.direction === 'down'
      if (eligible) {
        const outcome = this._deleteOwnedFiles(entry)
        result.localFileDeleted = outcome.deleted
        result.localFileError = outcome.error
      }
      const index = this.indexOf(entry.snapshot.id)
      if (index >= 0) {
        this._cancelPendingProgress(entry.snapshot.id)
        this.entries.splice(index, 1)
        this.emit('entriesReset')
        this._publishDelta([], [entry.snapshot.id])
        this.emit('activeCountChanged', this.activeCount())
        this.pumpQueue()
      }
      return result
    } finally {
      entry.removing = false
    }
  }

  async _awaitJobIdle(entry, options = {}) {
    const job = entry && entry.job
    if (!job || job.running !== true) return true
    const timeoutMs = Math.max(0, Number(options.timeoutMs) || this.removeQuiesceTimeoutMs)
    const stepMs = Math.max(1, Number(options.stepMs) || 20)
    const now = typeof this.clock === 'function' ? this.clock : () => Date.now()
    const started = now()
    while (job.running === true) {
      if (now() - started >= timeoutMs) return false
      await new Promise((resolve) => {
        const timer = this.schedule(resolve, stepMs)
        if (timer && typeof timer.unref === 'function') timer.unref()
      })
    }
    return true
  }

  // Only the two paths this entry itself produced. Never a directory, never a
  // sibling, never another entry's file.
  _deleteOwnedFiles(entry) {
    const destPath = String(entry.destPath || '')
    if (!destPath) return { deleted: false, error: '' }
    const shared = this.entries.some((other) => other !== entry && other &&
      other.snapshot.direction === 'down' && String(other.destPath || '') === destPath)
    if (shared) return { deleted: false, error: 'transfer target is shared' }
    let deleted = false
    let error = ''
    for (const target of [destPath, `${destPath}.part`]) {
      try {
        this.unlinkFile(target)
        deleted = true
      } catch (err) {
        if (err && err.code === 'ENOENT') continue
        // Report that a file survived without leaking the path itself.
        error = err && err.code ? String(err.code) : 'unlink failed'
      }
    }
    return { deleted, error }
  }

  _wireJob(job, id) {
    job.on('phase', (phase, attempt) => this.updatePhase(id, phase, attempt))
    job.on('progress', (done, total, attempt) => this.updateProgress(id, done, total, attempt))
    job.on('finished', (...args) => this.markFinished(id, this._eventAttempt(args)))
    job.on('failed', (reason, attempt) => this.markFailed(id, reason, attempt))
    job.on('paused', (attempt) => {
      const entry = this.entryById(id)
      if (entry && this._attemptMatches(entry, attempt) && entry.pauseRequested &&
          entry.snapshot.state === State.Running) {
        this.setLifecycle(entry, State.Paused, Phase.Paused)
      }
    })
  }

  _eventAttempt(args) {
    const value = Array.isArray(args) ? args.at(-1) : undefined
    return Number.isInteger(value) && value > 0 ? value : undefined
  }

  _attemptMatches(entry, attempt) {
    return Number.isInteger(attempt) && attempt > 0 && entry.attempt === attempt
  }

  _canStart(entry) {
    if (!entry || entry.removing || entry.snapshot.state !== State.Queued) return false
    return entry.snapshot.direction !== 'down' || this.activeDownloadCount() < this.downloadConcurrency
  }

  _queueProgress(snapshot) {
    const current = this.pendingProgress.get(snapshot.id)
    if (current) {
      current.snapshot = snapshot
      return
    }
    const pending = { snapshot, timer: null }
    pending.timer = this.schedule(() => {
      if (this.pendingProgress.get(snapshot.id) !== pending) return
      this.pendingProgress.delete(snapshot.id)
      this._publishDelta([pending.snapshot], [])
    }, this.progressIntervalMs)
    if (pending.timer && typeof pending.timer.unref === 'function') pending.timer.unref()
    this.pendingProgress.set(snapshot.id, pending)
  }

  _cancelPendingProgress(id) {
    const pending = this.pendingProgress.get(id)
    if (!pending) return
    this.pendingProgress.delete(id)
    this.cancelSchedule(pending.timer)
  }

  _publishDelta(upserts, removedIds) {
    if (!upserts.length && !removedIds.length) return null
    this.revision += 1
    const message = {
      kind: 'delta',
      revision: this.revision,
      upserts: upserts.map((entry) => ({ ...entry })),
      removedIds: removedIds.slice(),
    }
    this.emit('transferMessage', message)
    return message
  }

  dispose() {
    for (const id of [...this.pendingProgress.keys()]) this._cancelPendingProgress(id)
  }

  _isTerminal(state) {
    return state === State.Finished || state === State.Failed || state === State.Canceled
  }

  cancelUploadsOutsideEpoch(currentEpoch) {
    for (const entry of this.entries) {
      if (!entry || entry.removing || entry.snapshot.direction !== 'up' || entry.expectedAuthEpoch === undefined ||
          entry.expectedAuthEpoch === currentEpoch || entry.snapshot.state === State.Finished ||
          entry.snapshot.state === State.Canceled) continue
      if (entry.cancel) entry.cancel()
      entry.snapshot.error = ''
      this.setLifecycle(entry, State.Canceled, Phase.Canceled)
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
  Phase,
  safeFileName,
  uniquePath,
  localPathFromInput,
}
