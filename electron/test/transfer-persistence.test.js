'use strict'

const { test } = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const os = require('node:os')
const path = require('node:path')
const { Readable } = require('node:stream')
const { EventEmitter } = require('node:events')
const { TransferStore } = require('../services/persistence/transfer-store')
const { TransferManager, State } = require('../services/transfers/transfer-manager')

const SCOPE_A = 'a'.repeat(64)
const SCOPE_B = 'b'.repeat(64)

function tempDir() {
  return fs.mkdtempSync(path.join(os.tmpdir(), 'pikpak-transfer-'))
}

function waitFor(predicate, timeout = 2000) {
  const started = Date.now()
  return new Promise((resolve, reject) => {
    const tick = () => {
      if (predicate()) return resolve()
      if (Date.now() - started >= timeout) return reject(new Error('condition timed out'))
      setTimeout(tick, 5)
    }
    tick()
  })
}

class FakeJob extends EventEmitter {
  constructor(direction = 'down') {
    super()
    this.direction = direction
    this.running = false
    this.starts = 0
    this.fileId = 'file-id'
    this.destPath = ''
    this.stagingPath = ''
    this.filePath = ''
    this.parentId = 'parent-id'
  }

  start(attempt) {
    this.running = true
    this.starts += 1
    this.attempt = attempt
  }

  resume(attempt) { this.start(attempt) }
  pause() { this.running = false; this.emit('paused', this.attempt) }
  cancel() { this.running = false }
}

function managerWithStore(store, options = {}) {
  const manager = new TransferManager({
    store,
    maxConcurrent: 1,
    downloadConcurrency: 1,
    dataTransport: options.dataTransport,
    resolveDownloadUrl: options.resolveDownloadUrl,
    requestUploadProbe: options.requestUploadProbe,
    getAuthEpoch: options.getAuthEpoch,
    stagingDirectory: options.stagingDirectory || '',
    onPersistenceWarning: options.onPersistenceWarning,
    progressIntervalMs: 1,
  })
  return manager
}

test('TransferStore isolates account files and writes atomically', async () => {
  const root = tempDir()
  try {
    const store = new TransferStore(root)
    await store.upsert(SCOPE_A, {
      id: 'a1', direction: 'down', name: 'a', state: 'paused', total: 4, done: 2,
      createdAt: 1, fileId: 'f', destPath: 'C:/private/a', stagingPath: 'stage-a',
    })
    await store.upsert(SCOPE_B, {
      id: 'b1', direction: 'up', name: 'b', state: 'queued', total: 3, done: 0,
      createdAt: 2, sourcePath: 'C:/private/b', sourceSize: 3, parentId: 'p',
    })
    assert.deepEqual((await store.list(SCOPE_A)).map((x) => x.id), ['a1'])
    assert.deepEqual((await store.list(SCOPE_B)).map((x) => x.id), ['b1'])
    const raw = JSON.parse(fs.readFileSync(path.join(root, `${SCOPE_A}.json`), 'utf8'))
    assert.equal(raw[0].destPath, 'C:/private/a')
  } finally {
    fs.rmSync(root, { recursive: true, force: true })
  }
})

test('lifecycle persistence excludes progress ticks and drains queued writes', async () => {
  const calls = []
  let releaseDrain
  const drainPromise = new Promise((resolve) => { releaseDrain = resolve })
  let drained = false
  const store = {
    list: async () => [],
    upsert: async (scope, record) => { calls.push(['upsert', scope, record.state]) },
    remove: async () => {},
    drain: async () => { await drainPromise; drained = true },
  }
  const manager = managerWithStore(store)
  await manager.initialize(SCOPE_A, 1)
  const id = manager.enqueueManual('demo')
  await Promise.resolve()
  const entry = manager.entryById(id)
  const beforeProgress = calls.length
  manager.updateProgress(id, 1, 10, entry.attempt)
  manager.updateProgress(id, 2, 10, entry.attempt)
  assert.equal(calls.length, beforeProgress)
  manager.pause(id)
  manager.resume(id)
  manager.markFinished(id, entry.attempt)
  const disposing = manager.dispose()
  let disposeSettled = false
  disposing.finally(() => { disposeSettled = true })
  await new Promise((resolve) => setImmediate(resolve))
  assert.equal(drained, false)
  assert.equal(disposeSettled, false)
  releaseDrain()
  await disposing
  assert.equal(drained, true)
  assert.equal(disposeSettled, true)
  assert.deepEqual(calls.map((call) => call[2]), ['queued', 'running', 'paused', 'queued', 'running', 'finished'])
})

test('restored downloads stay paused and construct only after manual resume', async () => {
  const root = tempDir()
  const staging = path.join(root, 'transfer-staging')
  const destination = path.join(root, 'final.bin')
  let resolves = 0
  try {
    const store = new TransferStore(path.join(root, 'records'))
    await store.upsert(SCOPE_A, {
      id: 'down-1', direction: 'down', name: 'final.bin', state: 'running', total: 0, done: 0,
      createdAt: 1, accountScope: SCOPE_A, fileId: 'file-1', destPath: destination,
      stagingPath: '',
    })
    const manager = managerWithStore(store, {
      stagingDirectory: staging,
      resolveDownloadUrl: async () => { resolves += 1; return 'https://download.test/file' },
      dataTransport: async () => ({
        ok: true,
        status: 200,
        headers: { get: (name) => name === 'content-length' ? '2' : '' },
        body: Readable.from([Buffer.from('ok')]),
      }),
    })
    await manager.initialize(SCOPE_A, 1)
    assert.equal(manager.snapshot('down-1').state, State.Paused)
    assert.equal(resolves, 0)
    manager.resume('down-1')
    await waitFor(() => manager.snapshot('down-1').state === State.Finished)
    assert.equal(resolves, 1)
    assert.equal(fs.readFileSync(destination, 'utf8'), 'ok')
    assert.equal(manager.snapshot('down-1').destPath, undefined)
    await manager.dispose()
  } finally {
    fs.rmSync(root, { recursive: true, force: true })
  }
})

test('restored uploads fail closed when source is missing or changed', async () => {
  const root = tempDir()
  try {
    const store = new TransferStore(path.join(root, 'records'))
    const changedSource = path.join(root, 'changed.bin')
    fs.writeFileSync(changedSource, 'x')
    await store.upsert(SCOPE_A, {
      id: 'up-1', direction: 'up', name: 'source.bin', state: 'running', total: 4, done: 1,
      createdAt: 1, accountScope: SCOPE_A, sourcePath: changedSource,
      sourceSize: 4, parentId: 'p',
    })
    let probes = 0
    const manager = managerWithStore(store, {
      requestUploadProbe: async () => { probes += 1; return {} },
      dataTransport: async () => { throw new Error('must not upload') },
      getAuthEpoch: () => 1,
    })
    await manager.initialize(SCOPE_A, 1)
    manager.resume('up-1')
    await waitFor(() => manager.snapshot('up-1').state === State.Failed)
    assert.equal(probes, 0)
    await manager.dispose()
  } finally {
    fs.rmSync(root, { recursive: true, force: true })
  }
})

test('restored upload with unchanged source reruns the probe before completion', async () => {
  const root = tempDir()
  const source = path.join(root, 'source.bin')
  fs.writeFileSync(source, 'same')
  try {
    const store = new TransferStore(path.join(root, 'records'))
    await store.upsert(SCOPE_A, {
      id: 'up-ok', direction: 'up', name: 'source.bin', state: 'paused', total: 4, done: 4,
      createdAt: 1, sourcePath: source, sourceSize: 4, parentId: 'p',
    })
    let probes = 0
    const manager = managerWithStore(store, {
      requestUploadProbe: async () => {
        probes += 1
        return JSON.stringify({ file: { phase: 'PHASE_TYPE_COMPLETE', id: 'remote-id' } })
      },
      dataTransport: async () => { throw new Error('completed probe must not upload') },
      getAuthEpoch: () => 1,
    })
    await manager.initialize(SCOPE_A, 1)
    manager.resume('up-ok')
    await waitFor(() => manager.snapshot('up-ok').state === State.Finished)
    assert.equal(probes, 1)
    await manager.dispose()
  } finally {
    fs.rmSync(root, { recursive: true, force: true })
  }
})

test('renderer snapshots and transfer messages never contain Main-only paths', async () => {
  const paths = ['C:/private/dest', 'C:/private/stage', 'C:/private/source']
  const store = { list: async () => [], upsert: async () => {}, remove: async () => {}, drain: async () => {} }
  const manager = managerWithStore(store)
  const messages = []
  manager.on('transferMessage', (message) => messages.push(message))
  await manager.initialize(SCOPE_A, 1)
  const job = new FakeJob()
  job.destPath = paths[0]
  job.stagingPath = paths[1]
  job.fileId = 'file'
  const id = manager.enqueueDownload(job, 'safe-name')
  const serialized = JSON.stringify({ snapshots: manager.listSnapshots(), messages })
  for (const value of paths) assert.equal(serialized.includes(value), false)
  assert.equal(manager.snapshot(id).name, 'safe-name')
  await manager.dispose()
})

test('transfers restore barrier prevents a half-loaded list', async () => {
  let release
  const pending = new Promise((resolve) => { release = resolve })
  const store = {
    list: async () => pending,
    upsert: async () => {},
    remove: async () => {},
    drain: async () => {},
  }
  const manager = managerWithStore(store)
  const ready = manager.initialize(SCOPE_A, 1)
  let settled = false
  ready.finally(() => { settled = true })
  await new Promise((resolve) => setImmediate(resolve))
  assert.equal(settled, false)
  assert.deepEqual(manager.listSnapshots(), [])
  release([])
  await ready
  assert.equal(settled, true)
  await manager.dispose()
})

test('account generation zero remains valid while a stale restore cannot win', async () => {
  let releaseA
  const pendingA = new Promise((resolve) => { releaseA = resolve })
  const store = {
    list: async (scope) => scope === SCOPE_A ? pendingA : [{
      id: 'b-current', direction: 'down', name: 'b', state: 'paused', total: 0, done: 0,
      createdAt: 1, accountScope: SCOPE_B, fileId: 'b', destPath: 'b', stagingPath: '',
    }],
    upsert: async () => {},
    remove: async () => {},
    drain: async () => {},
  }
  const manager = managerWithStore(store)
  const first = manager.initialize(SCOPE_A, 0)
  await new Promise((resolve) => setImmediate(resolve))
  const second = manager.switchAccount(SCOPE_B, 1)
  await second
  releaseA([])
  await first
  assert.deepEqual(manager.listSnapshots().map((x) => x.id), ['b-current'])
  await manager.dispose()
})

test('account switching never exposes another account records', async () => {
  const root = tempDir()
  try {
    const store = new TransferStore(root)
    await store.upsert(SCOPE_A, {
      id: 'a1', direction: 'down', name: 'a', state: 'paused', total: 0, done: 0,
      createdAt: 1, fileId: 'fa', destPath: 'a', stagingPath: '',
    })
    await store.upsert(SCOPE_B, {
      id: 'b1', direction: 'down', name: 'b', state: 'paused', total: 0, done: 0,
      createdAt: 1, fileId: 'fb', destPath: 'b', stagingPath: '',
    })
    const manager = managerWithStore(store)
    await manager.initialize(SCOPE_A, 1)
    assert.deepEqual(manager.listSnapshots().map((x) => x.id), ['a1'])
    await manager.switchAccount(SCOPE_B, 2)
    assert.deepEqual(manager.listSnapshots().map((x) => x.id), ['b1'])
    await manager.switchAccount(SCOPE_A, 3)
    assert.deepEqual(manager.listSnapshots().map((x) => x.id), ['a1'])
    await manager.dispose()
  } finally {
    fs.rmSync(root, { recursive: true, force: true })
  }
})

test('startup cleanup removes only positively-owned terminal staging paths', async () => {
  const root = tempDir()
  const staging = path.join(root, 'transfer-staging')
  const userDownloads = path.join(root, 'downloads')
  fs.mkdirSync(staging, { recursive: true })
  fs.mkdirSync(userDownloads, { recursive: true })
  const owned = path.join(staging, 'owned.download')
  const paused = path.join(staging, 'paused.download')
  const unrelated = path.join(staging, 'unrelated.download')
  const outside = path.join(root, 'outside.download')
  fs.writeFileSync(owned, 'x'); fs.writeFileSync(`${owned}.part`, 'x')
  fs.writeFileSync(paused, 'x'); fs.writeFileSync(unrelated, 'x')
  fs.writeFileSync(outside, 'do not touch')
  fs.writeFileSync(path.join(userDownloads, 'other.part'), 'do not touch')
  try {
    const store = new TransferStore(path.join(root, 'records'))
    await store.upsert(SCOPE_A, { id: 'finished', direction: 'down', name: 'f', state: 'finished', createdAt: 1, fileId: 'f', destPath: 'd', stagingPath: owned })
    await store.upsert(SCOPE_A, { id: 'paused', direction: 'down', name: 'p', state: 'paused', createdAt: 1, fileId: 'p', destPath: 'd2', stagingPath: paused })
    await store.upsert(SCOPE_A, { id: 'canceled', direction: 'down', name: 'c', state: 'canceled', createdAt: 1, fileId: 'c', destPath: 'd3', stagingPath: outside })
    const manager = managerWithStore(store, { stagingDirectory: staging })
    await manager.initialize(SCOPE_A, 1)
    assert.equal(fs.existsSync(owned), false)
    assert.equal(fs.existsSync(`${owned}.part`), false)
    assert.equal(fs.existsSync(paused), true)
    assert.equal(fs.existsSync(unrelated), true)
    assert.equal(fs.existsSync(outside), true)
    assert.equal(fs.existsSync(path.join(userDownloads, 'other.part')), true)
    await manager.dispose()
  } finally {
    fs.rmSync(root, { recursive: true, force: true })
  }
})

test('persistence failure warns once without stopping transfer', async () => {
  let warnings = 0
  const manager = managerWithStore({
    list: async () => [],
    upsert: async () => { throw new Error('disk full') },
    remove: async () => {},
    drain: async () => {},
  }, { onPersistenceWarning: () => { warnings += 1 } })
  await manager.initialize(SCOPE_A, 1)
  const id = manager.enqueueManual('demo')
  const entry = manager.entryById(id)
  manager.pause(id)
  manager.resume(id)
  await new Promise((resolve) => setImmediate(resolve))
  assert.equal(manager.snapshot(id).state, State.Running)
  assert.equal(warnings, 1)
  await manager.dispose()
})
