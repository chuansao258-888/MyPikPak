'use strict'

const { EventEmitter } = require('node:events')
const fs = require('node:fs')
const path = require('node:path')
const { fileURLToPath } = require('node:url')
const crypto = require('node:crypto')
const { DownloadJob } = require('./download-job')
const { UploadJob } = require('./upload-job')
const { SpeedSampler } = require('./speed-sampler')
const { normalizeDownloadConcurrency, normalizeDownloadSpeedLimit, downloadSpeedBytesPerSecond } = require('./transfer-policy')
const { RateLimiter } = require('./rate-limiter')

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

function safeRelativePath(value) {
  const parts = String(value || '').split(/[\\/]+/)
    .map((part) => safeFileName(part).trim())
    .filter((part) => part && part !== '.' && part !== '..')
  return parts.join(path.sep) || 'download'
}

function uniquePath(dirPath, name, reservedPaths = new Set()) {
  const relative = safeRelativePath(name)
  const input = path.parse(relative)
  const baseName = input.name || input.base
  const suffix = input.ext
  const parent = input.dir ? path.join(dirPath, input.dir) : dirPath
  let candidate = path.join(parent, input.base)
  let index = 1
  while (reservedPaths.has(candidate) || fs.existsSync(candidate) || fs.existsSync(`${candidate}.part`)) {
    const nextName = suffix ? `${baseName} (${index})${suffix}` : `${baseName} (${index})`
    candidate = path.join(parent, nextName)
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
    this.downloadSpeedLimit = normalizeDownloadSpeedLimit(options.downloadSpeedLimit)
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
    this.rateLimiter = options.rateLimiter || new RateLimiter(downloadSpeedBytesPerSecond(this.downloadSpeedLimit), {
      clock: this.clock,
      scheduler: this.schedule,
      cancelScheduler: this.cancelSchedule,
    })
    this.progressIntervalMs = Math.max(1, Number(options.progressIntervalMs) || 100)
    this.removeQuiesceTimeoutMs = Math.max(1, Number(options.removeQuiesceTimeoutMs) || 5000)
    this.unlinkFile = typeof options.unlinkFile === 'function' ? options.unlinkFile : fs.unlinkSync
    this.renameFile = typeof options.renameFile === 'function' ? options.renameFile : fs.renameSync
    this.copyFile = typeof options.copyFile === 'function' ? options.copyFile : fs.copyFileSync
    this.store = options.store || null
    this.getAccountScope = typeof options.getAccountScope === 'function' ? options.getAccountScope : null
    this.accountScope = ''
    this.accountGeneration = 0
    this.stagingDirectory = options.stagingDirectory || ''
    this.persistenceWarning = typeof options.onPersistenceWarning === 'function'
      ? options.onPersistenceWarning
      : () => console.warn('transfer persistence degraded')
    this.persistenceWarningGeneration = null
    this.readyPromise = Promise.resolve()
    this.shutdownPromise = null
    this.revision = 0
    this.pendingProgress = new Map()
    this.entries = []
  }

  initialize(accountScope, generation = 0) {
    this.readyPromise = this._switchAccount(accountScope, generation, true)
    return this.readyPromise
  }

  switchAccount(accountScope, generation = this.accountGeneration + 1) {
    this.readyPromise = this._switchAccount(accountScope, generation, false)
    return this.readyPromise
  }

  ready() {
    return this.readyPromise
  }

  async _switchAccount(accountScope, generation, initial) {
    const nextScope = String(accountScope || '')
    this.accountScope = nextScope
    this.accountGeneration = generation
    this.persistenceWarningGeneration = null
    const previous = this.entries
    this.entries = []
    this.revision = 0
    if (!initial && previous.length) {
      for (const entry of previous) this._cancelPendingProgress(entry.snapshot.id)
      this.emit('entriesReset')
      this._publishDelta([], previous.map((entry) => entry.snapshot.id))
    }
    if (!this.store || !nextScope) return []
    const runGeneration = generation
    const records = await this.store.list(nextScope)
    if (runGeneration !== this.accountGeneration || nextScope !== this.accountScope) return []
    await this._cleanupOwnedStaging(records)
    this.entries = records.map((record) => this._restoreEntry(record))
    return this.listSnapshots()
  }

  _allocateStagingPath() {
    if (!this.stagingDirectory) return ''
    fs.mkdirSync(this.stagingDirectory, { recursive: true })
    return path.join(this.stagingDirectory, `${crypto.randomUUID()}.download`)
  }

  _restoreEntry(record) {
    const entry = this._newEntry(null, record.name, record.direction)
    entry.snapshot.id = record.id
    entry.snapshot.state = record.state === State.Queued || record.state === State.Running
      ? State.Paused
      : record.state
    entry.snapshot.phase = entry.snapshot.state === State.Paused ? Phase.Paused : this._phaseForState(entry.snapshot.state)
    entry.snapshot.total = record.total
    entry.snapshot.done = Math.min(record.done, record.total)
    entry.snapshot.progress = record.total > 0 ? Math.min(1, record.done / record.total) : 0
    entry.accountScope = record.accountScope
    entry.createdAt = record.createdAt || Date.now()
    entry.fileId = record.fileId || ''
    entry.destPath = record.destPath || ''
    entry.stagingPath = record.stagingPath || ''
    entry.sourcePath = record.sourcePath || ''
    entry.sourceSize = record.sourceSize || 0
    entry.parentId = record.parentId || ''
    entry.expectedAuthEpoch = this.getAuthEpoch ? this.getAuthEpoch() : undefined
    entry.createJob = entry.snapshot.direction === 'down'
      ? () => this._createDownloadJob(entry)
      : () => this._createUploadJob(entry)
    entry.start = (attempt) => this._startLazyEntry(entry, attempt)
    entry.resume = (attempt) => this._startLazyEntry(entry, attempt)
    entry.pause = () => {
      if (entry.job) entry.job.pause()
    }
    entry.cancel = () => {
      entry.cancelRequested = true
      if (entry.job) entry.job.cancel()
    }
    return entry
  }

  _phaseForState(state) {
    if (state === State.Finished) return Phase.Completed
    if (state === State.Failed) return Phase.Failed
    if (state === State.Canceled) return Phase.Canceled
    return Phase.Queued
  }

  async _createDownloadJob(entry) {
    if (!this.resolveDownloadUrl || !entry.fileId) throw new Error('download link cannot be resolved')
    const url = await this.resolveDownloadUrl(entry.fileId)
    let parsed
    try {
      parsed = new URL(String(url || ''))
    } catch {
      throw new Error('download link is invalid')
    }
    const stagingPath = entry.stagingPath || this._allocateStagingPath()
    const writePath = stagingPath || entry.destPath
    entry.stagingPath = writePath
    return new DownloadJob(entry.fileId, parsed, writePath, {
      transport: this.dataTransport,
      resolveUrl: this.resolveDownloadUrl,
      stagingPath: writePath,
      finalPath: stagingPath ? entry.destPath : '',
      rateLimiter: this.rateLimiter,
    })
  }

  async _createUploadJob(entry) {
    let stat
    try {
      stat = await fs.promises.stat(entry.sourcePath)
    } catch {
      throw new Error('upload source file is missing')
    }
    if (!stat.isFile()) throw new Error('upload source file is missing')
    if (stat.size !== entry.sourceSize) throw new Error('upload source file changed')
    return new UploadJob(entry.sourcePath, entry.parentId, {
      transport: this.dataTransport,
      probeRequest: this.requestUploadProbe,
      expectedAuthEpoch: entry.expectedAuthEpoch,
      getAuthEpoch: this.getAuthEpoch,
    })
  }

  _startLazyEntry(entry, attempt) {
    if (entry.job || entry.jobPromise) return
    entry.jobPromise = Promise.resolve()
      .then(() => entry.createJob())
      .then((job) => {
        if (entry.removing || entry.cancelRequested || entry.snapshot.state !== State.Running) {
          if (job && typeof job.cancel === 'function') job.cancel()
          return
        }
        this._attachJob(entry, job)
        if (entry.snapshot.direction === 'down') job.start(undefined, attempt)
        else job.start(attempt)
      })
      .catch((error) => {
        if (!entry.removing && entry.snapshot.state === State.Running) {
          this.markFailed(entry.snapshot.id, error && error.message ? error.message : String(error), attempt)
        }
      })
      .finally(() => {
        entry.jobPromise = null
      })
  }

  _attachJob(entry, job) {
    entry.job = job
    entry.start = (attempt) => entry.snapshot.direction === 'down'
      ? job.start(undefined, attempt)
      : job.start(attempt)
    entry.resume = (attempt) => job.resume(attempt)
    entry.pause = () => job.pause()
    entry.cancel = () => job.cancel()
    this._wireJob(job, entry.snapshot.id)
  }

  _serializeEntry(entry) {
    const common = {
      id: entry.snapshot.id,
      direction: entry.snapshot.direction,
      name: entry.snapshot.name,
      state: entry.snapshot.state,
      total: entry.snapshot.total,
      done: entry.snapshot.done,
      createdAt: entry.createdAt,
      accountScope: entry.accountScope,
    }
    if (entry.snapshot.direction === 'down') {
      return { ...common, fileId: entry.fileId, destPath: entry.destPath, stagingPath: entry.stagingPath }
    }
    return {
      ...common,
      sourcePath: entry.sourcePath,
      sourceSize: entry.sourceSize,
      parentId: entry.parentId,
    }
  }

  _persistEntry(entry) {
    if (!this.store || !this.accountScope || !entry || entry.accountScope !== this.accountScope) return
    const scope = this.accountScope
    const generation = this.accountGeneration
    Promise.resolve(this.store.upsert(scope, this._serializeEntry(entry))).catch(() => {
      this._reportPersistenceFailure(generation)
    })
  }

  _persistRemove(entry) {
    if (!this.store || !this.accountScope || !entry || entry.accountScope !== this.accountScope) return
    const scope = this.accountScope
    const generation = this.accountGeneration
    Promise.resolve(this.store.remove(scope, entry.snapshot.id)).catch(() => {
      this._reportPersistenceFailure(generation)
    })
  }

  _reportPersistenceFailure(generation) {
    if (this.persistenceWarningGeneration === generation) return
    this.persistenceWarningGeneration = generation
    try { this.persistenceWarning() } catch {}
  }

  async _cleanupOwnedStaging(records) {
    if (!this.stagingDirectory) return
    const root = path.resolve(this.stagingDirectory)
    for (const record of records) {
      if (record.state !== State.Finished && record.state !== State.Canceled) continue
      const stagingPath = String(record.stagingPath || '')
      if (!stagingPath) continue
      const resolved = path.resolve(stagingPath)
      const relative = path.relative(root, resolved)
      if (!relative || relative.startsWith('..' + path.sep) || path.isAbsolute(relative)) continue
      for (const target of [resolved, `${resolved}.part`]) {
        try {
          const stat = fs.statSync(target)
          if (stat.isFile()) fs.unlinkSync(target)
        } catch (error) {
          if (!error || error.code !== 'ENOENT') continue
        }
      }
    }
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

  setDownloadSpeedLimit(value) {
    const next = normalizeDownloadSpeedLimit(value)
    if (next === this.downloadSpeedLimit) return next
    this.downloadSpeedLimit = next
    if (this.rateLimiter && typeof this.rateLimiter.setRate === 'function') {
      this.rateLimiter.setRate(downloadSpeedBytesPerSecond(next))
    }
    this.emit('downloadSpeedLimitChanged', next)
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

  // Main-only lookup used by the shell reveal route. Never return this value
  // through an IPC response; the service consumes it immediately.
  localPathForReveal(id) {
    const entry = this.entryById(id)
    if (!entry || entry.snapshot.direction !== 'down' || entry.snapshot.state !== State.Finished) {
      throw new Error('completed download not found')
    }
    const destPath = String(entry.destPath || '')
    if (!destPath) throw new Error('local file is unavailable')
    return destPath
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
    for (const id of removedIds) {
      this._persistRemove({ snapshot: { id }, accountScope: this.accountScope })
    }
    return { cleared }
  }

  stateName(state) {
    return Object.values(State).includes(state) ? state : 'unknown'
  }

  enqueueDownload(job, name) {
    const entry = this._newEntry(job, name, 'down')
    // Main-only. The DownloadJob that owns the write is the sole source for
    // this path; callers cannot supply a competing target through options.
    entry.fileId = String((job && job.fileId) || '')
    entry.destPath = String((job && (job.finalPath || job.destPath)) || '')
    entry.stagingPath = String((job && job.stagingPath) || '')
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
    entry.sourcePath = String((job && job.filePath) || '')
    entry.sourceSize = Number.isSafeInteger(options.sourceSize) ? options.sourceSize : 0
    entry.parentId = String((job && job.parentId) || '')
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

  downloadUrl(fileId, name, url, relativePath = name) {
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
    const destPath = uniquePath(this.downloadDirectory, relativePath, reservedPaths)
    fs.mkdirSync(path.dirname(destPath), { recursive: true })
    const stagingPath = this._allocateStagingPath()
    const writePath = stagingPath || destPath
    const job = new DownloadJob(fileId, parsed, writePath, {
      transport: this.dataTransport,
      resolveUrl: this.resolveDownloadUrl,
      stagingPath: stagingPath || writePath,
      finalPath: stagingPath ? destPath : '',
      rateLimiter: this.rateLimiter,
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
      remoteName: options.remoteName,
      getAuthEpoch: this.getAuthEpoch,
    })
    const remoteName = String(options.remoteName || path.basename(filePath))
    return this.enqueueUpload(job, remoteName, { ...options, remoteName, sourceSize: stat.size })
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
    this._persistEntry(entry)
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
    this._persistEntry(entry)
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
    if (stateChanged) this._persistEntry(entry)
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
    // Lifecycle transitions are durable; progress ticks are deliberately not.
    this._persistEntry(entry)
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
      cancelRequested: false,
      createJob: null,
      jobPromise: null,
      fileId: '',
      destPath: '',
      stagingPath: '',
      sourcePath: '',
      sourceSize: 0,
      parentId: '',
      createdAt: Date.now(),
      accountScope: this.accountScope,
      expectedAuthEpoch: undefined,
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
      this._persistRemove(entry)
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
    const targets = [destPath, `${destPath}.part`]
    const stagingPath = String(entry.stagingPath || '')
    if (stagingPath && stagingPath !== destPath) {
      targets.push(stagingPath, `${stagingPath}.part`)
    }
    for (const target of [...new Set(targets)]) {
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
    job.on('finished', (...args) => this._handleJobFinished(id, this._eventAttempt(args)))
    job.on('failed', (reason, attempt) => this.markFailed(id, reason, attempt))
    job.on('paused', (attempt) => {
      const entry = this.entryById(id)
      if (entry && this._attemptMatches(entry, attempt) && entry.pauseRequested &&
          entry.snapshot.state === State.Running) {
        this.setLifecycle(entry, State.Paused, Phase.Paused)
      }
    })
  }

  _handleJobFinished(id, attempt) {
    const entry = this.entryById(id)
    if (!entry || entry.snapshot.direction !== 'down') {
      this.markFinished(id, attempt)
      return
    }
    if (!this._finalizeDownload(entry)) {
      this.markFailed(id, 'download could not be finalized', attempt)
      return
    }
    this.markFinished(id, attempt)
  }

  _finalizeDownload(entry) {
    if (!entry.stagingPath || !entry.destPath || entry.stagingPath === entry.destPath) return true
    if (fs.existsSync(entry.destPath)) return false
    try {
      this.renameFile(entry.stagingPath, entry.destPath)
      entry.stagingPath = ''
      return true
    } catch (error) {
      if (!error || error.code !== 'EXDEV') return false
      try {
        this.copyFile(entry.stagingPath, entry.destPath)
        this.unlinkFile(entry.stagingPath)
        entry.stagingPath = ''
        return true
      } catch {
        return false
      }
    }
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

  async dispose() {
    for (const id of [...this.pendingProgress.keys()]) this._cancelPendingProgress(id)
    if (this.shutdownPromise) return this.shutdownPromise
    this.shutdownPromise = (async () => {
      if (this.rateLimiter && typeof this.rateLimiter.dispose === 'function') this.rateLimiter.dispose()
      try { await this.readyPromise } catch {}
      if (this.store && typeof this.store.drain === 'function') await this.store.drain()
    })()
    return this.shutdownPromise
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
