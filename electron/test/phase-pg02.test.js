'use strict'

const test = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const os = require('node:os')
const path = require('node:path')
const { DownloadJob } = require('../services/transfers/download-job')
const { RateLimiter } = require('../services/transfers/rate-limiter')
const policy = require('../services/transfers/transfer-policy')
const { SettingsStore } = require('../services/persistence/settings-store')

function fakeScheduler() {
  let now = 0
  let nextId = 1
  const timers = new Map()
  let scheduleCount = 0
  return {
    clock: () => now,
    scheduler: (fn, delay) => { scheduleCount += 1; const id = nextId++; timers.set(id, { at: now + delay, fn }); return id },
    cancelScheduler: (id) => timers.delete(id),
    advance: (ms) => {
      now += ms
      let progressed = true
      while (progressed) {
        progressed = false
        for (const [id, timer] of [...timers]) {
          if (timer.at <= now) { timers.delete(id); timer.fn(); progressed = true }
        }
      }
    },
    pending: () => timers.size,
    scheduleCount: () => scheduleCount,
  }
}

test('download speed policy exposes only the four reviewed values', () => {
  assert.deepEqual(policy.DOWNLOAD_SPEED_LIMITS, { none: 'none', '1m': 1048576, '5m': 5242880, '10m': 10485760 })
  assert.equal(policy.normalizeDownloadSpeedLimit('bogus'), 'none')
  assert.equal(policy.downloadSpeedBytesPerSecond('5m'), 5242880)
  assert.throws(() => new RateLimiter(0), /finite positive/)
  const limiter = new RateLimiter(10)
  assert.throws(() => limiter.acquire(1.5), /safe integer/)
})

test('rate limiter is shared-budget FIFO and wakes from an injected clock', async () => {
  const fake = fakeScheduler()
  const limiter = new RateLimiter(10, fake)
  await limiter.acquire(10)
  let first = false
  let second = false
  const p1 = limiter.acquire(1).then(() => { first = true })
  const p2 = limiter.acquire(1).then(() => { second = true })
  assert.equal(first, false)
  assert.equal(second, false)
  assert.equal(fake.pending(), 1)
  fake.advance(200)
  await p1
  assert.equal(first, true)
  await p2
  assert.equal(second, true)
})

test('head abort re-evaluates the queue while tail abort does not replace the timer', async () => {
  const fake = fakeScheduler()
  const limiter = new RateLimiter(10, fake)
  await limiter.acquire(10)
  const head = new AbortController()
  const tail = new AbortController()
  const p1 = limiter.acquire(2, head.signal).catch((error) => error.name)
  const p2 = limiter.acquire(1, tail.signal).catch((error) => error.name)
  assert.equal(fake.pending(), 1)
  assert.equal(fake.scheduleCount(), 1)
  tail.abort()
  assert.equal(fake.pending(), 1)
  assert.equal(fake.scheduleCount(), 1)
  head.abort()
  assert.equal(fake.pending(), 0)
  assert.equal(await p1, 'AbortError')
  assert.equal(await p2, 'AbortError')
  limiter.dispose()
  assert.equal(fake.pending(), 0)
})

test('lowering a finite rate clamps accumulated tokens to the new capacity', async () => {
  const fake = fakeScheduler()
  const limiter = new RateLimiter(10, fake)
  await limiter.acquire(10)
  fake.advance(1000)
  limiter.setRate(1)
  await limiter.acquire(1)
  let released = false
  const waiting = limiter.acquire(1).then(() => { released = true })
  await Promise.resolve()
  assert.equal(released, false)
  assert.equal(fake.pending(), 1)
  fake.advance(1000)
  await waiting
  assert.equal(released, true)
})

test('none bypasses and finite/none transitions settle waiters without stale timers', async () => {
  const fake = fakeScheduler()
  const limiter = new RateLimiter(10, fake)
  await limiter.acquire(10)
  const waiting = limiter.acquire(2)
  assert.equal(fake.pending(), 1)
  limiter.setRate('none')
  await waiting
  assert.equal(fake.pending(), 0)
  limiter.setRate(10)
  await limiter.acquire(10)
  const debt = limiter.acquire(11)
  assert.equal(fake.pending(), 1)
  limiter.dispose()
  await assert.rejects(debt, /disposed/)
  assert.equal(fake.pending(), 0)
})

test('legacy Wi-Fi preference is ignored and never rewritten', () => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'pg02-settings-'))
  const file = path.join(root, 'settings.json')
  try {
    fs.writeFileSync(file, JSON.stringify({ preferences: { downloadLimitOnWifiOnly: true, downloadSpeedLimit: '5m' } }))
    const store = new SettingsStore(file)
    const prefs = store.preferences()
    assert.equal(prefs.downloadSpeedLimit, '5m')
    assert.equal(Object.prototype.hasOwnProperty.call(prefs, 'downloadLimitOnWifiOnly'), false)
    store.setPreference('downloadSpeedLimit', '10m')
    const saved = JSON.parse(fs.readFileSync(file, 'utf8'))
    assert.equal(Object.prototype.hasOwnProperty.call(saved.preferences, 'downloadLimitOnWifiOnly'), false)
  } finally { fs.rmSync(root, { recursive: true, force: true }) }
})

test('none speed takes the zero-acquire path during a complete download', async () => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'pg02-download-'))
  const dest = path.join(root, 'file.bin')
  let acquireCalls = 0
  const limiter = { rate: 'none', acquire: async () => { acquireCalls += 1 } }
  try {
    const job = new DownloadJob('f1', 'https://example.test/file.bin', dest, {
      rateLimiter: limiter,
      transport: async () => ({ ok: true, status: 200, headers: { get: (name) => String(name).toLowerCase() === 'content-length' ? '3' : '' }, body: [Buffer.from('abc')] }),
    })
    await new Promise((resolve, reject) => { job.once('finished', resolve); job.once('failed', reject); job.start() })
    assert.equal(acquireCalls, 0)
  } finally { fs.rmSync(root, { recursive: true, force: true }) }
})

test('oversized chunks and mid-debt rate changes eventually settle', async () => {
  const fake = fakeScheduler()
  const limiter = new RateLimiter(1, fake)
  const oversized = limiter.acquire(3)
  fake.advance(2000)
  await oversized
  const debt = limiter.acquire(2)
  limiter.setRate(0.5)
  fake.advance(4000)
  await debt
})
