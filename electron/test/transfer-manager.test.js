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
  }
  start() { this.started += 1 }
  resume() { this.resumed += 1 }
  pause() { this.paused += 1; this.emit('paused') }
  cancel() { this.canceled += 1 }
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

  first.emit('progress', 5, 10)
  assert.strictEqual(manager.snapshot(firstId).progress, 0.5)
  first.emit('finished')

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

test('upload completion emits one path-free event after the running-state guard', () => {
  const manager = new TransferManager({ maxConcurrent: 1 })
  const job = new FakeJob()
  const events = []
  manager.on('transferFinished', (event) => events.push(event))
  const id = manager.enqueueUpload(job, 'safe.bin', { expectedAuthEpoch: 5 })

  job.emit('finished')
  job.emit('finished')

  assert.deepStrictEqual(events, [{ id, direction: 'up' }])
  assert.doesNotMatch(JSON.stringify(events), /[A-Za-z]:\\|file:\/\//)
})

test('prior-epoch uploads are canceled from queued running paused and failed states and cannot resume', () => {
  let epoch = 2
  const manager = new TransferManager({ maxConcurrent: 1, getAuthEpoch: () => epoch })
  const jobs = [new FakeJob(), new FakeJob(), new FakeJob(), new FakeJob()]
  const ids = jobs.map((job, index) => manager.enqueueUpload(job, `upload-${index}`, { expectedAuthEpoch: 2 }))
  manager.pause(ids[0])
  jobs[0].emit('failed', 'old failure')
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
  job.emit('paused')
  job.emit('progress', 8, 10)
  job.emit('finished')
  job.emit('failed', 'late failure')

  assert.deepStrictEqual(manager.snapshot(id), {
    id,
    name: 'download.bin',
    direction: 'down',
    state: State.Canceled,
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
  job.emit('paused')

  assert.strictEqual(manager.snapshot(id).state, State.Running)
  assert.strictEqual(job.resumed, 1)
})

test('a failed transfer can retry through the existing resume command', () => {
  const manager = new TransferManager({ maxConcurrent: 1, dataTransport: async () => ({ ok: true, status: 200 }) })
  const job = new FakeJob()
  const id = manager.enqueueDownload(job, 'download.bin')

  job.emit('failed', 'temporary network failure')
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
  finishedDownload.emit('finished')
  failedUpload.emit('failed', 'failed')
  manager.cancel(canceledUploadId)
  finishedUpload.emit('finished')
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

  job.emit('failed', 'failed https://cdn.example/file?access_token=secret at C:\\Users\\name\\private.bin')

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
