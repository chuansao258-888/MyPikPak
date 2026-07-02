const test = require('node:test')
const assert = require('node:assert')
const { EventEmitter } = require('node:events')
const fs = require('node:fs')
const os = require('node:os')
const path = require('node:path')
const { pathToFileURL } = require('node:url')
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
  const manager = new TransferManager({ maxConcurrent: 1, fetchImpl: async () => ({ ok: true, status: 200 }) })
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
  const manager = new TransferManager({ maxConcurrent: 1, fetchImpl: async () => ({ ok: true, status: 200 }) })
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
