const test = require('node:test')
const assert = require('node:assert')
const { EventEmitter } = require('node:events')
const fs = require('node:fs')
const os = require('node:os')
const path = require('node:path')
const { pathToFileURL } = require('node:url')
const { sanitizeErrorReason } = require('../services/api/pikpak-api-transport')
const {
  TransferManager,
  State,
  Phase,
  safeFileName,
  uniquePath,
  localPathFromInput,
} = require('../services/transfers/transfer-manager')

class FakeJob extends EventEmitter {
  constructor() {
    super()
    this.started = 0
    this.resumed = 0
    this.paused = 0
    this.canceled = 0
    this.attempts = []
  }
  start(first, second) {
    this.started += 1
    this.attempts.push(second === undefined ? first : second)
  }
  resume(attempt) { this.resumed += 1; this.attempts.push(attempt) }
  pause() { this.paused += 1; this.emitCurrent('paused') }
  cancel() { this.canceled += 1 }
  currentAttempt() { return this.attempts.at(-1) }
  emitCurrent(event, ...args) { this.emit(event, ...args, this.currentAttempt()) }
}

test('filename and local path helpers match the Qt transfer behavior', () => {
  assert.strictEqual(safeFileName('bad:/name?.txt'), 'bad__name_.txt')

  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'pikpak-transfer-'))
  fs.writeFileSync(path.join(dir, 'movie.mkv'), 'existing')
  assert.strictEqual(path.basename(uniquePath(dir, 'movie.mkv')), 'movie (1).mkv')

  const local = path.join(dir, 'movie.mkv')
  assert.strictEqual(localPathFromInput(pathToFileURL(local).toString()), local)
})

test('TransferManager pumps queued jobs up to max concurrency and advances after finish', () => {
  const manager = new TransferManager({ maxConcurrent: 1, dataTransport: async () => ({ ok: true, status: 200 }) })
  const first = new FakeJob()
  const second = new FakeJob()

  const firstId = manager.enqueueDownload(first, 'first')
  const secondId = manager.enqueueDownload(second, 'second')

  assert.strictEqual(first.started, 1)
  assert.strictEqual(second.started, 0)
  assert.strictEqual(manager.snapshot(firstId).state, State.Running)
  assert.strictEqual(manager.snapshot(secondId).state, State.Queued)

  first.emitCurrent('progress', 5, 10)
  assert.strictEqual(manager.snapshot(firstId).progress, 0.5)
  first.emitCurrent('finished')

  assert.strictEqual(manager.snapshot(firstId).state, State.Finished)
  assert.strictEqual(second.started, 1)
  assert.strictEqual(manager.snapshot(secondId).state, State.Running)
})

test('TransferManager pause resume and cancel update snapshots and jobs', () => {
  const manager = new TransferManager({ maxConcurrent: 1, dataTransport: async () => ({ ok: true, status: 200 }) })
  const job = new FakeJob()
  const id = manager.enqueueUpload(job, 'upload.bin')

  manager.pause(id)
  assert.strictEqual(job.paused, 1)
  assert.strictEqual(manager.snapshot(id).state, State.Paused)

  manager.resume(id)
  assert.strictEqual(job.resumed, 1)
  assert.strictEqual(manager.snapshot(id).state, State.Running)

  manager.cancel(id)
  assert.strictEqual(job.canceled, 1)
  assert.strictEqual(manager.snapshot(id).state, State.Canceled)
})

test('TransferManager exposes validated phases and recent transfer speed only while transferring', () => {
  let now = 0
  const manager = new TransferManager({
    maxConcurrent: 1,
    clock: () => now,
    dataTransport: async () => ({ ok: true, status: 200 }),
  })
  const job = new FakeJob()
  const id = manager.enqueueUpload(job, 'upload.bin')
  const attempt = job.attempts[0]

  assert.strictEqual(manager.snapshot(id).state, State.Running)
  assert.strictEqual(manager.snapshot(id).phase, Phase.Preparing)

  job.emit('phase', Phase.Hashing, attempt)
  job.emit('progress', 0, 1000, attempt)
  assert.strictEqual(manager.snapshot(id).speed, 0)
  assert.strictEqual(manager.snapshot(id).eta, -1)

  job.emit('phase', Phase.Connecting, attempt)
  job.emit('phase', Phase.Transferring, attempt)
  job.emit('progress', 100, 1000, attempt)
  now = 1000
  job.emit('progress', 300, 1000, attempt)

  assert.strictEqual(manager.snapshot(id).speed, 200)
  assert.strictEqual(manager.snapshot(id).eta, 3)

  job.emit('phase', Phase.Retrying, attempt)
  assert.strictEqual(manager.snapshot(id).speed, 0)
  assert.strictEqual(manager.snapshot(id).eta, -1)
})

test('TransferManager ignores invalid phases and events from an older attempt', () => {
  const manager = new TransferManager({ maxConcurrent: 1 })
  const job = new FakeJob()
  const id = manager.enqueueDownload(job, 'download.bin')
  const firstAttempt = job.attempts[0]

  job.emit('phase', Phase.Connecting, firstAttempt)
  manager.pause(id)
  manager.resume(id)
  const secondAttempt = job.attempts[1]

  assert.strictEqual(manager.snapshot(id).phase, Phase.Preparing)
  job.emit('phase', Phase.Transferring, firstAttempt)
  job.emit('progress', 900, 1000, firstAttempt)
  job.emit('finished', 'stale.bin', firstAttempt)
  assert.strictEqual(manager.snapshot(id).phase, Phase.Preparing)
  assert.strictEqual(manager.snapshot(id).done, 0)
  assert.strictEqual(manager.snapshot(id).state, State.Running)

  job.emit('phase', Phase.Completed, secondAttempt)
  assert.strictEqual(manager.snapshot(id).phase, Phase.Preparing)
  job.emit('phase', Phase.Connecting, secondAttempt)
  assert.strictEqual(manager.snapshot(id).phase, Phase.Connecting)
})

test('TransferManager rejects events that do not identify the current attempt', () => {
  const manager = new TransferManager({ maxConcurrent: 1 })
  const job = new FakeJob()
  const id = manager.enqueueDownload(job, 'download.bin')

  job.emit('phase', Phase.Connecting)
  job.emit('progress', 900, 1000)
  job.emit('finished', 'stale.bin')
  job.emit('failed', 'stale failure')

  assert.deepStrictEqual(manager.snapshot(id), {
    id,
    name: 'download.bin',
    direction: 'down',
    state: State.Running,
    phase: Phase.Preparing,
    done: 0,
    total: 0,
    progress: 0,
    speed: 0,
    eta: -1,
    error: '',
  })
})

test('TransferManager enforces the complete running phase transition table', () => {
  const paths = new Map([
    [Phase.Preparing, []],
    [Phase.Hashing, [Phase.Hashing]],
    [Phase.Connecting, [Phase.Hashing, Phase.Connecting]],
    [Phase.Transferring, [Phase.Connecting, Phase.Transferring]],
    [Phase.Retrying, [Phase.Connecting, Phase.Transferring, Phase.Retrying]],
  ])
  const allowed = new Map([
    [Phase.Preparing, new Set([Phase.Preparing, Phase.Hashing, Phase.Connecting])],
    [Phase.Hashing, new Set([Phase.Hashing, Phase.Connecting])],
    [Phase.Connecting, new Set([Phase.Connecting, Phase.Transferring, Phase.Retrying])],
    [Phase.Transferring, new Set([Phase.Transferring, Phase.Retrying])],
    [Phase.Retrying, new Set([Phase.Retrying, Phase.Connecting])],
  ])

  for (const [source, path] of paths) {
    for (const target of Object.values(Phase)) {
      const manager = new TransferManager({ maxConcurrent: 1 })
      const job = new FakeJob()
      const id = manager.enqueueUpload(job, 'upload.bin')
      const attempt = job.currentAttempt()
      for (const phase of path) assert.strictEqual(manager.updatePhase(id, phase, attempt), true)

      const accepted = manager.updatePhase(id, target, attempt)
      assert.strictEqual(accepted, allowed.get(source).has(target), `${source} -> ${target}`)
      assert.strictEqual(manager.snapshot(id).phase, accepted ? target : source, `${source} -> ${target}`)
    }
  }
})

test('TransferManager maps control and terminal states and keeps unknown-size ETA unavailable', () => {
  let now = 0
  const manager = new TransferManager({ maxConcurrent: 1, clock: () => now })
  const job = new FakeJob()
  const id = manager.enqueueDownload(job, 'download.bin')

  job.emitCurrent('phase', Phase.Connecting)
  job.emitCurrent('phase', Phase.Transferring)
  job.emitCurrent('progress', 10, 0)
  now = 1000
  job.emitCurrent('progress', 30, 0)
  assert.ok(manager.snapshot(id).speed > 0)
  assert.strictEqual(manager.snapshot(id).eta, -1)

  manager.pause(id)
  assert.deepStrictEqual(
    [manager.snapshot(id).state, manager.snapshot(id).phase, manager.snapshot(id).speed, manager.snapshot(id).eta],
    [State.Paused, Phase.Paused, 0, -1],
  )
  manager.resume(id)
  assert.deepStrictEqual(
    [manager.snapshot(id).state, manager.snapshot(id).phase],
    [State.Running, Phase.Preparing],
  )

  job.emitCurrent('failed', 'temporary network failure')
  assert.deepStrictEqual(
    [manager.snapshot(id).state, manager.snapshot(id).phase, manager.snapshot(id).speed, manager.snapshot(id).eta],
    [State.Failed, Phase.Failed, 0, -1],
  )
  manager.resume(id)
  assert.deepStrictEqual(
    [manager.snapshot(id).state, manager.snapshot(id).phase],
    [State.Running, Phase.Preparing],
  )

  job.emitCurrent('finished', 'download.bin')
  assert.deepStrictEqual(
    [manager.snapshot(id).state, manager.snapshot(id).phase, manager.snapshot(id).speed, manager.snapshot(id).eta],
    [State.Finished, Phase.Completed, 0, -1],
  )
})

test('upload completion emits one path-free event after the running-state guard', () => {
  const manager = new TransferManager({ maxConcurrent: 1 })
  const job = new FakeJob()
  const events = []
  manager.on('transferFinished', (event) => events.push(event))
  const id = manager.enqueueUpload(job, 'safe.bin', { expectedAuthEpoch: 5 })

  job.emitCurrent('finished')
  job.emitCurrent('finished')

  assert.deepStrictEqual(events, [{ id, direction: 'up' }])
  assert.doesNotMatch(JSON.stringify(events), /[A-Za-z]:\\|file:\/\//)
})

test('prior-epoch uploads are canceled from queued running paused and failed states and cannot resume', () => {
  let epoch = 2
  const manager = new TransferManager({ maxConcurrent: 1, getAuthEpoch: () => epoch })
  const jobs = [new FakeJob(), new FakeJob(), new FakeJob(), new FakeJob()]
  const ids = jobs.map((job, index) => manager.enqueueUpload(job, `upload-${index}`, { expectedAuthEpoch: 2 }))
  manager.pause(ids[0])
  jobs[0].emitCurrent('failed', 'old failure')
  manager.pause(ids[1])
  epoch = 3

  manager.cancelUploadsOutsideEpoch(epoch)
  for (const id of ids) assert.strictEqual(manager.snapshot(id).state, State.Canceled)
  manager.resume(ids[0])
  assert.strictEqual(manager.snapshot(ids[0]).state, State.Canceled)
})

test('late job events cannot overwrite canceled transfer state', () => {
  const manager = new TransferManager({ maxConcurrent: 1, dataTransport: async () => ({ ok: true, status: 200 }) })
  const job = new FakeJob()
  const id = manager.enqueueDownload(job, 'download.bin')

  manager.cancel(id)
  job.emitCurrent('paused')
  job.emitCurrent('progress', 8, 10)
  job.emitCurrent('finished')
  job.emitCurrent('failed', 'late failure')

  assert.deepStrictEqual(manager.snapshot(id), {
    id,
    name: 'download.bin',
    direction: 'down',
    state: State.Canceled,
    phase: Phase.Canceled,
    done: 0,
    total: 0,
    progress: 0,
    speed: 0,
    eta: -1,
    error: '',
  })
})

test('a late paused event from the aborted run cannot undo a rapid resume', () => {
  const manager = new TransferManager({ maxConcurrent: 1, dataTransport: async () => ({ ok: true, status: 200 }) })
  const job = new FakeJob()
  const id = manager.enqueueDownload(job, 'download.bin')

  manager.pause(id)
  manager.resume(id)
  job.emit('paused', job.attempts[0])

  assert.strictEqual(manager.snapshot(id).state, State.Running)
  assert.strictEqual(job.resumed, 1)
})

test('a failed transfer can retry through the existing resume command', () => {
  const manager = new TransferManager({ maxConcurrent: 1, dataTransport: async () => ({ ok: true, status: 200 }) })
  const job = new FakeJob()
  const id = manager.enqueueDownload(job, 'download.bin')

  job.emitCurrent('failed', 'temporary network failure')
  assert.strictEqual(manager.snapshot(id).state, State.Failed)

  manager.resume(id)

  assert.strictEqual(manager.snapshot(id).state, State.Running)
  assert.strictEqual(manager.snapshot(id).error, '')
  assert.strictEqual(job.resumed, 1)
})

test('clearFinished removes only finished records and emits one collection update', () => {
  const manager = new TransferManager({ maxConcurrent: 10, dataTransport: async () => ({ ok: true, status: 200 }) })
  const finishedDownload = new FakeJob()
  const runningUpload = new FakeJob()
  const failedUpload = new FakeJob()
  const canceledUpload = new FakeJob()
  const finishedUpload = new FakeJob()
  const finishedDownloadId = manager.enqueueDownload(finishedDownload, 'done-down.bin')
  const runningUploadId = manager.enqueueUpload(runningUpload, 'running-up.bin')
  const failedUploadId = manager.enqueueUpload(failedUpload, 'failed-up.bin')
  const canceledUploadId = manager.enqueueUpload(canceledUpload, 'canceled-up.bin')
  const finishedUploadId = manager.enqueueUpload(finishedUpload, 'done-up.bin')
  finishedDownload.emitCurrent('finished')
  failedUpload.emitCurrent('failed', 'failed')
  manager.cancel(canceledUploadId)
  finishedUpload.emitCurrent('finished')
  let resets = 0
  manager.on('entriesReset', () => { resets += 1 })

  assert.deepStrictEqual(manager.clearFinished(), { cleared: 2 })
  assert.strictEqual(resets, 1)
  assert.deepStrictEqual(manager.listSnapshots().map((item) => [item.id, item.state]), [
    [runningUploadId, State.Running],
    [failedUploadId, State.Failed],
    [canceledUploadId, State.Canceled],
  ])
  assert.deepStrictEqual(manager.snapshot(finishedDownloadId), {})
  assert.deepStrictEqual(manager.snapshot(finishedUploadId), {})
})

test('transfer snapshots sanitize provider URLs, tokens, and local paths', () => {
  const manager = new TransferManager({
    maxConcurrent: 1,
    dataTransport: async () => ({ ok: true, status: 200 }),
    sanitizeError: sanitizeErrorReason,
  })
  const job = new FakeJob()
  const id = manager.enqueueDownload(job, 'download.bin')

  job.emitCurrent('failed', 'failed https://cdn.example/file?access_token=secret at C:\\Users\\name\\private.bin')

  const error = manager.snapshot(id).error
  assert.strictEqual(error.includes('cdn.example'), false)
  assert.strictEqual(error.includes('secret'), false)
  assert.strictEqual(error.includes('Users\\name'), false)
})

test('TransferManager never falls back to global fetch when data transport is absent', () => {
  const previousFetch = global.fetch
  let globalCalls = 0
  global.fetch = async () => {
    globalCalls += 1
    return { ok: true, status: 200 }
  }
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'pikpak-transfer-no-fallback-'))
  try {
    const manager = new TransferManager({ downloadDirectory: dir })
    const id = manager.downloadUrl('f1', 'file.bin', 'https://example.com/file.bin')

    assert.strictEqual(id, '')
    assert.strictEqual(globalCalls, 0)
  } finally {
    global.fetch = previousFetch
  }
})

test('TransferManager combines the global and download limits without head-of-line blocking uploads', () => {
  const manager = new TransferManager({ maxConcurrent: 5, downloadConcurrency: 1 })
  const firstDownload = new FakeJob()
  const blockedDownload = new FakeJob()
  const eligibleUpload = new FakeJob()

  const firstId = manager.enqueueDownload(firstDownload, 'first-download')
  const blockedId = manager.enqueueDownload(blockedDownload, 'blocked-download')
  const uploadId = manager.enqueueUpload(eligibleUpload, 'eligible-upload')

  assert.strictEqual(manager.snapshot(firstId).state, State.Running)
  assert.strictEqual(manager.snapshot(blockedId).state, State.Queued)
  assert.strictEqual(manager.snapshot(uploadId).state, State.Running)
  assert.strictEqual(manager.activeCount(), 2)
  assert.strictEqual(manager.activeDownloadCount(), 1)

  firstDownload.emitCurrent('finished')
  assert.strictEqual(manager.snapshot(blockedId).state, State.Running)
})

test('TransferManager normalizes download limits and lowering never preempts active jobs', () => {
  const manager = new TransferManager({ maxConcurrent: 5, downloadConcurrency: 5 })
  const jobs = Array.from({ length: 5 }, () => new FakeJob())
  const ids = jobs.map((job, index) => manager.enqueueDownload(job, `download-${index}`))
  assert.strictEqual(manager.activeDownloadCount(), 5)

  assert.strictEqual(manager.setDownloadConcurrency(1), 1)
  assert.strictEqual(manager.activeDownloadCount(), 5)
  assert.ok(ids.every((id) => manager.snapshot(id).state === State.Running))

  const queued = new FakeJob()
  const queuedId = manager.enqueueDownload(queued, 'queued')
  assert.strictEqual(manager.snapshot(queuedId).state, State.Queued)
  assert.strictEqual(manager.setDownloadConcurrency(2), 2)
  assert.strictEqual(manager.snapshot(queuedId).state, State.Queued)

  for (const value of [3, 5]) assert.strictEqual(manager.setDownloadConcurrency(value), value)
  assert.strictEqual(manager.snapshot(queuedId).state, State.Queued)
  jobs[0].emitCurrent('finished')
  assert.strictEqual(manager.snapshot(queuedId).state, State.Running)

  assert.strictEqual(manager.setDownloadConcurrency(4), 3)
  assert.strictEqual(manager.setDownloadConcurrency('invalid'), 3)
})

test('TransferManager coalesces ordinary progress into one revision and keeps terminal updates immediate', () => {
  const timers = []
  const manager = new TransferManager({
    maxConcurrent: 1,
    setTimeout: (callback, delay) => {
      const timer = { callback, delay, canceled: false }
      timers.push(timer)
      return timer
    },
    clearTimeout: (timer) => { timer.canceled = true },
  })
  const messages = []
  const job = new FakeJob()
  const id = manager.enqueueDownload(job, 'download')
  manager.on('transferMessage', (message) => messages.push(message))
  job.emitCurrent('phase', Phase.Connecting)
  job.emitCurrent('phase', Phase.Transferring)
  messages.length = 0
  const baseline = manager.revision

  job.emitCurrent('progress', 1, 10)
  job.emitCurrent('progress', 2, 10)
  job.emitCurrent('progress', 3, 10)
  assert.strictEqual(messages.length, 0)
  assert.strictEqual(timers.length, 1)
  assert.strictEqual(timers[0].delay, 100)

  timers[0].callback()
  assert.deepStrictEqual(messages, [{
    kind: 'delta',
    revision: baseline + 1,
    upserts: [{ ...manager.snapshot(id) }],
    removedIds: [],
  }])

  messages.length = 0
  job.emitCurrent('progress', 4, 10)
  job.emitCurrent('finished', 'download.bin')
  assert.strictEqual(timers[1].canceled, true)
  assert.strictEqual(messages.length, 1)
  assert.strictEqual(messages[0].upserts[0].state, State.Finished)
  assert.strictEqual(messages[0].upserts[0].done, 4)
})

test('TransferManager snapshots and removal deltas use one exact monotonic revision sequence', () => {
  const manager = new TransferManager({ maxConcurrent: 1 })
  const messages = []
  manager.on('transferMessage', (message) => messages.push(message))
  const first = new FakeJob()
  const second = new FakeJob()
  const firstId = manager.enqueueDownload(first, 'first')
  const secondId = manager.enqueueDownload(second, 'second')

  assert.deepStrictEqual(messages.map((message) => message.revision), [1, 2, 3])
  assert.deepStrictEqual(manager.snapshotEnvelope(), {
    kind: 'snapshot',
    revision: 3,
    entries: manager.listSnapshots(),
  })

  first.emitCurrent('finished')
  const beforeClear = manager.revision
  assert.deepStrictEqual(manager.clearFinished(), { cleared: 1 })
  assert.deepStrictEqual(messages.at(-1), {
    kind: 'delta',
    revision: beforeClear + 1,
    upserts: [],
    removedIds: [firstId],
  })
  assert.ok(manager.snapshot(secondId).id)
})
