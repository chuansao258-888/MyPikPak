'use strict'

const test = require('node:test')
const assert = require('node:assert')
const { EventEmitter } = require('node:events')
const { PlaybackHistoryObserver } = require('../services/player/playback-history-observer')
const { accountScopeFromAccessToken } = require('../services/search/global-file-indexer')

function accessToken(subject) {
  const payload = Buffer.from(JSON.stringify({ sub: subject })).toString('base64url')
  return `header.${payload}.signature`
}

function fixture() {
  const player = new EventEmitter()
  const authListeners = new Set()
  const auth = {
    accessToken: accessToken('user-a'),
    authEpoch: 1,
    onSessionChanged(listener) {
      authListeners.add(listener)
      return () => authListeners.delete(listener)
    },
  }
  const records = []
  const clears = []
  const store = {
    async record(scope, record) { records.push({ scope, record: { ...record } }); return record },
    async list() { return records.map((item) => item.record) },
    async clear(scope) { clears.push(scope); return { cleared: true } },
  }
  let now = 1000
  let timer = null
  const observer = new PlaybackHistoryObserver({
    store, auth, player, writeIntervalMs: 15000,
    now: () => now,
    setTimeout: (callback, delay) => { timer = { callback, delay }; return timer },
    clearTimeout: (handle) => { if (timer === handle) timer = null },
  })
  const started = (fileId = 'v1') => ({
    type: 'started',
    snapshot: {
      current: { fileId, title: `Video ${fileId}`, mimeType: 'video/mp4' },
      position: 0,
      duration: 100,
    },
  })
  return {
    observer, player, auth, records, clears, authListeners, started,
    setNow(value) { now = value },
    timer() { return timer },
    fireTimer() { const pending = timer; timer = null; if (pending) pending.callback() },
  }
}

test('observer records video starts, debounces progress, and flushes on stop', async () => {
  const f = fixture()
  f.player.emit('event', f.started())
  await new Promise((resolve) => setImmediate(resolve))
  assert.strictEqual(f.records.length, 1)
  assert.strictEqual(f.records[0].scope, accountScopeFromAccessToken(f.auth.accessToken))
  f.setNow(2000)
  f.player.emit('event', { type: 'position', snapshot: { position: 20, duration: 100 } })
  assert.strictEqual(f.records.length, 1)
  assert.strictEqual(f.timer().delay, 14000)
  f.setNow(16000)
  f.fireTimer()
  await new Promise((resolve) => setImmediate(resolve))
  assert.strictEqual(f.records.length, 2)
  assert.strictEqual(f.records[1].record.position, 20)
  f.setNow(17000)
  f.player.emit('event', { type: 'stopped', snapshot: { position: 0, duration: 0 } })
  await new Promise((resolve) => setImmediate(resolve))
  assert.strictEqual(f.records.length, 3)
  assert.strictEqual(f.records[2].record.position, 20)
  await f.observer.dispose()
})

test('replacement flushes the previous file and image starts are ignored', async () => {
  const f = fixture()
  f.player.emit('event', f.started('v1'))
  await new Promise((resolve) => setImmediate(resolve))
  f.player.emit('event', f.started('v2'))
  await new Promise((resolve) => setImmediate(resolve))
  assert.deepStrictEqual(f.records.map((item) => item.record.fileId), ['v1', 'v1', 'v2'])
  f.player.emit('event', {
    type: 'started', snapshot: { current: { fileId: 'img', title: 'Image', mimeType: 'image/jpeg' } },
  })
  await new Promise((resolve) => setImmediate(resolve))
  assert.deepStrictEqual(f.records.map((item) => item.record.fileId), ['v1', 'v1', 'v2', 'v2'])
  await f.observer.dispose()
})

test('session changes and clear cancel stale timers without resolving a new account', async () => {
  const f = fixture()
  f.player.emit('event', f.started())
  await new Promise((resolve) => setImmediate(resolve))
  f.player.emit('event', { type: 'position', snapshot: { position: 25, duration: 100 } })
  const staleTimer = f.timer()
  f.auth.accessToken = accessToken('user-b')
  f.auth.authEpoch = 2
  for (const listener of f.authListeners) listener(2)
  assert.strictEqual(f.timer(), null)
  staleTimer.callback()
  await new Promise((resolve) => setImmediate(resolve))
  assert.strictEqual(f.records.length, 1)

  f.player.emit('event', f.started('v2'))
  await new Promise((resolve) => setImmediate(resolve))
  f.player.emit('event', { type: 'position', snapshot: { position: 10, duration: 100 } })
  const pending = f.timer()
  await f.observer.clear()
  pending.callback()
  await new Promise((resolve) => setImmediate(resolve))
  assert.deepStrictEqual(f.clears, [accountScopeFromAccessToken(f.auth.accessToken)])
  assert.strictEqual(f.records.filter((item) => item.record.fileId === 'v2').length, 1)
  await f.observer.dispose()
})

test('signed-out access is rejected and write failure never interrupts player events', async () => {
  const f = fixture()
  f.observer._store.record = async () => { throw new Error('disk unavailable') }
  assert.doesNotThrow(() => f.player.emit('event', f.started()))
  await new Promise((resolve) => setImmediate(resolve))
  f.auth.accessToken = ''
  f.auth.authEpoch = 2
  for (const listener of f.authListeners) listener(2)
  assert.throws(() => f.observer.list(), { code: 'not_signed_in' })
  await assert.rejects(f.observer.clear(), { code: 'not_signed_in' })
  await f.observer.dispose()
})
