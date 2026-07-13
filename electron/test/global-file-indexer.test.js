const test = require('node:test')
const assert = require('node:assert')
const fs = require('node:fs')
const os = require('node:os')
const path = require('node:path')
const { FileIndexDb } = require('../services/persistence/file-index-db')
const {
  GlobalFileIndexer,
  accountScopeFromAccessToken,
  retryDelaySeconds,
} = require('../services/search/global-file-indexer')

function accessToken(subject) {
  const payload = Buffer.from(JSON.stringify({ sub: subject })).toString('base64url')
  return `header.${payload}.signature`
}

function fixture() {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'pikpak-global-index-'))
  const db = new FileIndexDb(path.join(dir, 'index.db'))
  const auth = { accessToken: accessToken('user-a') }
  return { db, auth }
}

function page(files, nextPageToken = '') {
  return { ok: true, error: '', files, nextPageToken }
}

test('account scope hashes only the stable token subject', () => {
  const first = accountScopeFromAccessToken(accessToken('user-a'))
  const second = accountScopeFromAccessToken(accessToken('user-a'))
  assert.match(first, /^[a-f0-9]{64}$/)
  assert.strictEqual(first, second)
  assert.notStrictEqual(first, accountScopeFromAccessToken(accessToken('user-b')))
  assert.strictEqual(accountScopeFromAccessToken('not-a-jwt'), '')
})

test('indexer traverses every nested folder/page with at most two workers', async () => {
  const { db, auth } = fixture()
  let active = 0
  let maxActive = 0
  const calls = []
  const client = {
    async listFiles(parentId, token) {
      calls.push(`${parentId}:${token}`)
      active += 1
      maxActive = Math.max(maxActive, active)
      await new Promise((resolve) => setTimeout(resolve, 5))
      active -= 1
      if (!parentId) return page([
        { id: 'a', name: 'A', kind: 'drive#folder' },
        { id: 'b', name: 'B', kind: 'drive#folder' },
        { id: 'c', name: 'C', kind: 'drive#folder' },
        { id: 'root-file', name: 'Root file', kind: 'drive#file' },
      ])
      if (parentId === 'a') return page([
        { id: 'a1', name: 'A1', kind: 'drive#folder' },
        { id: 'a-file', name: 'A file', kind: 'drive#file' },
      ])
      if (parentId === 'b' && !token) return page([
        { id: 'b-file-1', name: 'B file one', kind: 'drive#file' },
      ], 'next-b')
      if (parentId === 'b') return page([
        { id: 'b-file-2', name: 'B file two', kind: 'drive#file' },
      ])
      if (parentId === 'a1') return page([
        { id: 'nested', name: 'Nested file', kind: 'drive#file' },
      ])
      return page([])
    },
  }

  const indexer = new GlobalFileIndexer({ db, client, auth })
  const status = await indexer.rebuild()
  assert.strictEqual(status.status, 'ready')
  assert.ok(maxActive <= 2)
  assert.ok(calls.includes('b:next-b'))
  assert.ok(calls.indexOf('a1:') > calls.indexOf('a:'))
  const result = indexer.query('', 100, 0)
  assert.deepStrictEqual(
    new Set(result.files.map((file) => file.id)),
    new Set(['a', 'b', 'c', 'root-file', 'a1', 'a-file', 'b-file-1', 'b-file-2', 'nested'])
  )
  assert.strictEqual(result.status.discoveredFolderCount, 5)
  db.close()
})

test('429 retry uses clamped Retry-After and stops after three retries', async () => {
  const { db, auth } = fixture()
  const waits = []
  let attempts = 0
  const error = new Error('rate limited')
  error.status = 429
  error.retryAfterSeconds = 120
  const indexer = new GlobalFileIndexer({
    db,
    auth,
    sleep: async (milliseconds) => waits.push(milliseconds),
    client: {
      async listFiles() {
        attempts += 1
        if (attempts < 4) throw error
        return page([])
      },
    },
  })

  await indexer.rebuild()
  assert.strictEqual(attempts, 4)
  assert.deepStrictEqual(waits, [60000, 60000, 60000])
  assert.strictEqual(retryDelaySeconds({ retryAfterSeconds: 0 }), 1)
  assert.strictEqual(retryDelaySeconds({ retryAfterSeconds: 61 }), 60)

  attempts = 0
  const failing = new GlobalFileIndexer({
    db,
    auth,
    sleep: async () => {},
    client: { async listFiles() { attempts += 1; throw error } },
  })
  await assert.rejects(failing.rebuild(), error)
  assert.strictEqual(attempts, 4)
  assert.strictEqual(failing.status().status, 'failed')
  assert.strictEqual(failing.status().hasCompleteIndex, true)
  db.close()
})

test('page timeout fails a partial first build without publishing it', async () => {
  const { db, auth } = fixture()
  const indexer = new GlobalFileIndexer({
    db,
    auth,
    pageTimeoutMs: 10,
    client: {
      listFiles(parentId, token, options) {
        return new Promise((resolve, reject) => {
          options.signal.addEventListener('abort', () => {
            const error = new Error('aborted')
            error.name = 'AbortError'
            reject(error)
          }, { once: true })
        })
      },
    },
  })

  await assert.rejects(indexer.rebuild(), { code: 'index_page_timeout' })
  assert.strictEqual(indexer.status().status, 'failed')
  assert.strictEqual(indexer.status().hasCompleteIndex, false)
  assert.throws(() => indexer.query('anything', 10, 0), { code: 'index_not_ready' })
  db.close()
})

test('cancel aborts workers and removes the building generation', async () => {
  const { db, auth } = fixture()
  const indexer = new GlobalFileIndexer({
    db,
    auth,
    client: {
      listFiles(parentId, token, options) {
        return new Promise((resolve, reject) => {
          options.signal.addEventListener('abort', () => {
            const error = new Error('aborted')
            error.name = 'AbortError'
            reject(error)
          }, { once: true })
        })
      },
    },
  })

  const build = indexer.rebuild()
  await new Promise((resolve) => setImmediate(resolve))
  assert.deepStrictEqual(await indexer.cancel(), { cancelled: true })
  await assert.rejects(build, { code: 'index_cancelled' })
  assert.strictEqual(indexer.status().status, 'cancelled')
  assert.strictEqual(indexer.status().buildingGeneration, null)
  db.close()
})

test('a cloud mutation during rebuild cancels the partial generation and marks the old one stale', async () => {
  const { db, auth } = fixture()
  let block = false
  const client = {
    listFiles(parentId, token, options) {
      if (!block) return Promise.resolve(page([{ id: 'old', name: 'Old complete', kind: 'drive#file' }]))
      return new Promise((resolve, reject) => {
        options.signal.addEventListener('abort', () => {
          const error = new Error('aborted')
          error.name = 'AbortError'
          reject(error)
        }, { once: true })
      })
    },
  }
  const indexer = new GlobalFileIndexer({ db, client, auth })
  await indexer.rebuild()
  block = true
  const rebuild = indexer.rebuild()
  await new Promise((resolve) => setImmediate(resolve))

  assert.strictEqual(indexer.markStale(), true)
  await assert.rejects(rebuild, { code: 'index_cancelled' })
  await new Promise((resolve) => setImmediate(resolve))

  const status = indexer.status()
  assert.strictEqual(status.status, 'stale')
  assert.strictEqual(status.hasCompleteIndex, true)
  assert.deepStrictEqual(indexer.query('', 10, 0).files.map((file) => file.id), ['old'])
  db.close()
})

test('a worker failure aborts and waits for sibling workers before generation cleanup', async () => {
  const { db, auth } = fixture()
  let siblingSettled = false
  const failure = new Error('provider failure')
  failure.code = 'api_http_500'
  const indexer = new GlobalFileIndexer({
    db,
    auth,
    client: {
      listFiles(parentId, token, options) {
        if (!parentId) return Promise.resolve(page([
          { id: 'a', name: 'A', kind: 'drive#folder' },
          { id: 'b', name: 'B', kind: 'drive#folder' },
        ]))
        if (parentId === 'a') return Promise.reject(failure)
        return new Promise((resolve, reject) => {
          options.signal.addEventListener('abort', () => {
            siblingSettled = true
            const error = new Error('aborted')
            error.name = 'AbortError'
            reject(error)
          }, { once: true })
        })
      },
    },
  })

  await assert.rejects(indexer.rebuild(), failure)
  assert.strictEqual(siblingSettled, true)
  assert.strictEqual(indexer.status().status, 'failed')
  assert.strictEqual(indexer.status().lastErrorCode, 'api_http_500')
  db.close()
})

test('same-account session replacement restarts a failed first build', async () => {
  const { db, auth } = fixture()
  let fail = true
  const client = {
    async listFiles() {
      if (fail) {
        const error = new Error('expired session')
        error.code = 'refresh_failed'
        throw error
      }
      return page([{ id: 'ready', name: 'Ready file', kind: 'drive#file' }])
    },
  }
  const indexer = new GlobalFileIndexer({ db, client, auth })
  await assert.rejects(indexer.rebuild(), { code: 'refresh_failed' })
  assert.strictEqual(indexer.status().hasCompleteIndex, false)

  fail = false
  auth.accessToken = accessToken('user-a')
  const immediate = await indexer.sessionChanged()
  assert.strictEqual(immediate.status, 'building')
  while (indexer.status().status === 'building') {
    await new Promise((resolve) => setImmediate(resolve))
  }

  assert.strictEqual(indexer.status().status, 'ready')
  assert.deepStrictEqual(indexer.query('', 10, 0).files.map((file) => file.id), ['ready'])
  db.close()
})

test('a repeated page token fails the private generation instead of looping', async () => {
  const { db, auth } = fixture()
  let calls = 0
  const indexer = new GlobalFileIndexer({
    db,
    auth,
    client: {
      async listFiles() {
        calls += 1
        return page([{ id: `file-${calls}`, name: 'File', kind: 'drive#file' }], 'same-token')
      },
    },
  })

  await assert.rejects(indexer.rebuild(), { code: 'index_page_token_cycle' })
  assert.strictEqual(calls, 2)
  assert.strictEqual(indexer.status().status, 'failed')
  assert.strictEqual(indexer.status().hasCompleteIndex, false)
  db.close()
})

test('collection and star patch methods stay behind the account-scoped index owner', async () => {
  const { db, auth } = fixture()
  const indexer = new GlobalFileIndexer({
    db,
    auth,
    client: { async listFiles() {
      return page([
        { id: 'new', name: 'New', kind: 'drive#file', created: 200, modified: 200, starred: true },
        { id: 'old', name: 'Old', kind: 'drive#file', created: 100, modified: 100, starred: false },
      ])
    } },
  })
  await indexer.rebuild()
  assert.deepStrictEqual(indexer.recent(10, 0).files.map((file) => file.id), ['new', 'old'])
  assert.deepStrictEqual(indexer.starred(10, 0).files.map((file) => file.id), ['new'])
  assert.strictEqual(indexer.patchStarred('old', true), true)
  assert.deepStrictEqual(indexer.starred(10, 0).files.map((file) => file.id), ['new', 'old'])
  db.close()
})
