'use strict'

const test = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const os = require('node:os')
const path = require('node:path')
const { TransferManager, State } = require('../services/transfers/transfer-manager')

function tempDir() {
  return fs.mkdtempSync(path.join(os.tmpdir(), 'pikpak-remove-'))
}

function fakeJob(overrides = {}) {
  return {
    running: false,
    canceled: false,
    start() {},
    resume() {},
    cancel() { this.canceled = true },
    pause() {},
    on() {},
    ...overrides,
  }
}

function fakeDownloadJob(destPath, overrides = {}) {
  return fakeJob({ destPath, ...overrides })
}

function manager(options = {}) {
  return new TransferManager({ removeQuiesceTimeoutMs: 200, ...options })
}

test('removing a record deletes only that entry own target and part file', async () => {
  const dir = tempDir()
  const dest = path.join(dir, 'mine.bin')
  const sibling = path.join(dir, 'someone-else.bin')
  const siblingPart = path.join(dir, 'someone-else.bin.part')
  const otherEntry = path.join(dir, 'other-transfer.bin')
  fs.writeFileSync(dest, 'a')
  fs.writeFileSync(`${dest}.part`, 'a')
  fs.writeFileSync(sibling, 'b')
  fs.writeFileSync(siblingPart, 'b')
  fs.writeFileSync(otherEntry, 'c')

  const tm = manager()
  const id = tm.enqueueDownload(fakeDownloadJob(dest), 'mine.bin')
  tm.enqueueDownload(fakeDownloadJob(otherEntry), 'other-transfer.bin')

  const result = await tm.removeEntry(id, { deleteLocalFile: true })

  assert.equal(result.removed, true)
  assert.equal(result.localFileDeleted, true)
  assert.equal(result.localFileError, '')
  assert.equal(fs.existsSync(dest), false)
  assert.equal(fs.existsSync(`${dest}.part`), false)
  // Everything the entry did not own survives, including the directory.
  assert.equal(fs.existsSync(sibling), true)
  assert.equal(fs.existsSync(siblingPart), true)
  assert.equal(fs.existsSync(otherEntry), true)
  assert.equal(fs.existsSync(dir), true)
  fs.rmSync(dir, { recursive: true, force: true })
})

test('removing an upload record never deletes the local source file', async () => {
  const dir = tempDir()
  const source = path.join(dir, 'source.txt')
  fs.writeFileSync(source, 'payload')

  const tm = manager()
  const id = tm.enqueueUpload(fakeJob(), 'source.txt')
  // Even if a destPath somehow leaked onto an upload entry, direction wins.
  tm.entryById(id).destPath = source

  const result = await tm.removeEntry(id, { deleteLocalFile: true })

  assert.equal(result.removed, true)
  assert.equal(result.localFileDeleted, false)
  assert.equal(fs.existsSync(source), true)
  fs.rmSync(dir, { recursive: true, force: true })
})

test('a running download is cancelled and awaited before its file is unlinked', async () => {
  const dir = tempDir()
  const dest = path.join(dir, 'active.bin')
  fs.writeFileSync(dest, 'partial')
  fs.writeFileSync(`${dest}.part`, 'partial')

  const order = []
  let filesPresentBeforeSettling = null
  const job = fakeJob({
    destPath: dest,
    running: true,
    cancel() {
      order.push('cancel')
      // The real job clears `running` from an async finally, not synchronously.
      setTimeout(() => {
        order.push('job-settled')
        filesPresentBeforeSettling = [fs.existsSync(dest), fs.existsSync(`${dest}.part`)]
        job.running = false
      }, 30)
    },
  })

  const tm = manager()
  const id = tm.enqueueDownload(job, 'active.bin')
  tm.entries[0].snapshot.state = State.Running

  const result = await tm.removeEntry(id, { deleteLocalFile: true })
  order.push('unlink-checked')

  assert.deepEqual(order, ['cancel', 'job-settled', 'unlink-checked'])
  assert.deepEqual(filesPresentBeforeSettling, [true, true])
  assert.equal(result.localFileDeleted, true)
  assert.equal(fs.existsSync(dest), false)
  assert.equal(fs.existsSync(`${dest}.part`), false)
  fs.rmSync(dir, { recursive: true, force: true })
})

test('a job that never stops keeps both its record and file so its writer stays tracked', async () => {
  const dir = tempDir()
  const dest = path.join(dir, 'stuck.bin')
  fs.writeFileSync(dest, 'data')

  const started = []
  const tm = manager({ maxConcurrent: 1, removeQuiesceTimeoutMs: 40 })
  const id = tm.enqueueDownload(fakeDownloadJob(dest, { running: true, cancel() {} }), 'stuck.bin')
  tm.entries[0].snapshot.state = State.Running
  tm.enqueueDownload(fakeDownloadJob(path.join(dir, 'queued.bin'), {
    start() { started.push('queued') },
  }), 'queued.bin')

  const result = await tm.removeEntry(id, { deleteLocalFile: true })

  assert.deepEqual(result, { removed: false, reason: 'transfer did not stop in time' })
  assert.equal(tm.count(), 2)
  // Refusing to unlink or free the slot is the safe outcome while it writes.
  assert.equal(fs.existsSync(dest), true)
  assert.deepEqual(started, [])
  fs.rmSync(dir, { recursive: true, force: true })
})

test('removal without the option leaves the file and still drops the record', async () => {
  const dir = tempDir()
  const dest = path.join(dir, 'keep.bin')
  fs.writeFileSync(dest, 'keep')

  const tm = manager()
  const id = tm.enqueueDownload(fakeDownloadJob(dest), 'keep.bin')

  const result = await tm.removeEntry(id)

  assert.equal(result.removed, true)
  assert.equal(result.localFileDeleted, false)
  assert.equal(fs.existsSync(dest), true)
  assert.equal(tm.count(), 0)
  fs.rmSync(dir, { recursive: true, force: true })
})

test('removal publishes one removal delta and drops the row', async () => {
  const messages = []
  const tm = manager()
  tm.on('transferMessage', (message) => messages.push(message))
  const id = tm.enqueueDownload(fakeDownloadJob(''), 'gone.bin')
  messages.length = 0

  await tm.removeEntry(id)

  assert.equal(tm.count(), 0)
  assert.equal(tm.indexOf(id), -1)
  const removals = messages.filter((m) => m.removedIds && m.removedIds.length)
  assert.equal(removals.length, 1)
  assert.deepEqual(removals[0].removedIds, [id])
})

test('an unknown id and a concurrent second removal are both refused', async () => {
  const tm = manager()
  assert.deepEqual(await tm.removeEntry('missing'), { removed: false, reason: 'not_found' })

  const job = fakeDownloadJob('', { running: true, cancel() { setTimeout(() => { job.running = false }, 20) } })
  const id = tm.enqueueDownload(job, 'busy.bin')
  tm.entries[0].snapshot.state = State.Running

  const [first, second] = await Promise.all([tm.removeEntry(id), tm.removeEntry(id)])
  const outcomes = [first, second].sort((a, b) => Number(b.removed) - Number(a.removed))
  assert.equal(outcomes[0].removed, true)
  assert.deepEqual(outcomes[1], { removed: false, reason: 'in_progress' })
})

test('a missing target file is not an error and the record still goes away', async () => {
  const dir = tempDir()
  const dest = path.join(dir, 'never-written.bin')

  const tm = manager()
  const id = tm.enqueueDownload(fakeDownloadJob(dest), 'never-written.bin')

  const result = await tm.removeEntry(id, { deleteLocalFile: true })

  assert.equal(result.removed, true)
  assert.equal(result.localFileDeleted, false)
  assert.equal(result.localFileError, '')
  fs.rmSync(dir, { recursive: true, force: true })
})

test('a filesystem delete failure keeps the record result path-free and reports only its code', async () => {
  const dir = tempDir()
  const dest = path.join(dir, 'secret-name.bin')
  fs.writeFileSync(dest, 'x')

  const tm = manager({
    unlinkFile() {
      const error = new Error(`cannot delete ${dest}`)
      error.code = 'EACCES'
      throw error
    },
  })
  const id = tm.enqueueDownload(fakeDownloadJob(dest), 'secret-name.bin')
  const result = await tm.removeEntry(id, { deleteLocalFile: true })

  const serialized = JSON.stringify(result)
  assert.equal(result.removed, true)
  assert.equal(result.localFileDeleted, false)
  assert.equal(result.localFileError, 'EACCES')
  assert.equal(fs.existsSync(dest), true)
  assert.equal(serialized.includes(dir), false)
  assert.equal(serialized.includes('secret-name'), false)
  fs.rmSync(dir, { recursive: true, force: true })
})

test('a running removal frees its concurrency slot only after the job becomes idle', async () => {
  const tm = manager({ maxConcurrent: 1 })
  const started = []
  const makeJob = (name, overrides = {}) => fakeDownloadJob('', {
    start() { started.push(name); this.running = true },
    ...overrides,
  })
  const firstJob = makeJob('first', {
    cancel() { setTimeout(() => { this.running = false }, 30) },
  })
  const first = tm.enqueueDownload(firstJob, 'first.bin')
  tm.enqueueDownload(makeJob('second'), 'second.bin')

  assert.deepEqual(started, ['first'])
  const removal = tm.removeEntry(first)
  assert.deepEqual(started, ['first'])
  await removal

  assert.deepEqual(started, ['first', 'second'])
})

test('a failed entry being removed cannot be resumed into an untracked writer', async () => {
  const dir = tempDir()
  const dest = path.join(dir, 'failed.bin')
  fs.writeFileSync(dest, 'partial')
  let resumes = 0
  const job = fakeDownloadJob(dest, {
    running: true,
    resume() { resumes += 1; this.running = true },
  })
  const tm = manager()
  const id = tm.enqueueDownload(job, 'failed.bin')
  tm.entryById(id).snapshot.state = State.Failed

  const removal = tm.removeEntry(id, { deleteLocalFile: true })
  tm.resume(id)
  job.running = false
  const result = await removal

  assert.equal(resumes, 0)
  assert.equal(result.removed, true)
  assert.equal(fs.existsSync(dest), false)
  fs.rmSync(dir, { recursive: true, force: true })
})

test('a caller-supplied enqueue option cannot override the DownloadJob owned path', async () => {
  const dir = tempDir()
  const owned = path.join(dir, 'owned.bin')
  const attacker = path.join(dir, 'attacker.bin')
  fs.writeFileSync(owned, 'owned')
  fs.writeFileSync(attacker, 'attacker')
  const tm = manager()
  const id = tm.enqueueDownload(fakeDownloadJob(owned), 'owned.bin', { destPath: attacker })

  await tm.removeEntry(id, { deleteLocalFile: true })

  assert.equal(fs.existsSync(owned), false)
  assert.equal(fs.existsSync(attacker), true)
  fs.rmSync(dir, { recursive: true, force: true })
})

test('legacy duplicate targets fail closed rather than deleting a shared file', async () => {
  const dir = tempDir()
  const shared = path.join(dir, 'shared.bin')
  fs.writeFileSync(shared, 'shared')
  const tm = manager()
  const first = tm.enqueueDownload(fakeDownloadJob(shared), 'first.bin')
  tm.enqueueDownload(fakeDownloadJob(shared), 'second.bin')

  const result = await tm.removeEntry(first, { deleteLocalFile: true })

  assert.equal(result.removed, true)
  assert.equal(result.localFileDeleted, false)
  assert.equal(result.localFileError, 'transfer target is shared')
  assert.equal(fs.existsSync(shared), true)
  fs.rmSync(dir, { recursive: true, force: true })
})

test('queued same-name downloads reserve distinct targets before either file exists', async () => {
  const dir = tempDir()
  const abortError = () => {
    const error = new Error('aborted')
    error.name = 'AbortError'
    return error
  }
  const tm = manager({
    maxConcurrent: 1,
    downloadDirectory: dir,
    dataTransport: async (_url, options) => new Promise((_resolve, reject) => {
      if (options.signal.aborted) return reject(abortError())
      options.signal.addEventListener('abort', () => reject(abortError()), { once: true })
    }),
  })
  const first = tm.downloadUrl('file-1', 'same-name.bin', 'https://download.example/one')
  const second = tm.downloadUrl('file-2', 'same-name.bin', 'https://download.example/two')
  const firstPath = tm.entryById(first).destPath
  const secondPath = tm.entryById(second).destPath

  assert.notEqual(firstPath, secondPath)
  assert.equal(fs.existsSync(firstPath), false)
  assert.equal(fs.existsSync(secondPath), false)
  fs.writeFileSync(secondPath, 'belongs to second')
  await tm.removeEntry(first, { deleteLocalFile: true })

  assert.equal(fs.existsSync(secondPath), true)
  tm.cancel(second)
  await new Promise((resolve) => setImmediate(resolve))
  fs.rmSync(dir, { recursive: true, force: true })
})

test('an auth epoch change cannot release an upload that is already removing', async () => {
  let cancels = 0
  const job = fakeJob({
    running: true,
    cancel() { cancels += 1 },
  })
  const tm = manager()
  const id = tm.enqueueUpload(job, 'source.bin', { expectedAuthEpoch: 1 })
  tm.entryById(id).snapshot.state = State.Running

  const removal = tm.removeEntry(id)
  tm.cancelUploadsOutsideEpoch(2)
  assert.equal(tm.snapshot(id).state, State.Running)
  assert.equal(cancels, 1)
  job.running = false

  const result = await removal
  assert.equal(result.removed, true)
  assert.equal(tm.count(), 0)
})
