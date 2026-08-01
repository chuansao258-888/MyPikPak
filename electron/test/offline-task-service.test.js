'use strict'

const test = require('node:test')
const assert = require('node:assert')
const {
  OfflineTaskService,
  normalizeLink,
  batchEntries,
  MAX_BATCH_TEXT_LENGTH,
} = require('../services/cloud/offline-task-service')

function apiError(status, message = `HTTP ${status}`) {
  const error = new Error(message)
  error.status = status
  error.code = `api_http_${status}`
  return error
}

test('cloud link validation accepts only supported schemes and bounded magnets', () => {
  assert.strictEqual(normalizeLink(' https://example.test/a '), 'https://example.test/a')
  assert.match(normalizeLink('magnet:?xt=urn:btih:abcdef'), /^magnet:/)
  assert.throws(() => normalizeLink('ftp://example.test/a'), /unsupported/)
  assert.throws(() => normalizeLink('magnet:?dn=no-hash'), /info hash/)
  assert.throws(() => normalizeLink(`https://example.test/${'x'.repeat(8192)}`), /8192/)
})

test('batch parsing retains first exact normalized entry and original line number', () => {
  assert.deepStrictEqual(batchEntries('\r\n https://one.test/a \r\nhttps://one.test/a\nmagnet:?xt=urn:btih:abc'), [
    { line: 2, value: 'https://one.test/a' },
    { line: 4, value: 'magnet:?xt=urn:btih:abc' },
  ])
  assert.throws(() => batchEntries(''), error => error.code === 'offline_batch_empty')
  assert.throws(
    () => batchEntries(Array.from({ length: 101 }, (_, index) => `https://example.test/${index}`).join('\n')),
    error => error.code === 'offline_batch_too_many'
  )
  assert.throws(
    () => batchEntries(' '.repeat(MAX_BATCH_TEXT_LENGTH + 1)),
    error => error.code === 'offline_batch_too_large'
  )
})

test('batch continues local and received item failures, then stops with unattempted lines', async () => {
  const calls = []
  let stale = 0
  const auth = { authEpoch: 7 }
  const client = {
    async offlineAdd(link, parentId, options) {
      calls.push({ link, parentId, options })
      if (link.includes('/conflict')) throw apiError(409, 'HTTP 409 rejected')
      if (link.includes('/auth')) throw apiError(401, 'HTTP 401 source https://secret.example/a')
      return { taskId: 'task', fileId: 'file' }
    },
  }
  const service = new OfflineTaskService({ client, auth, markStale: () => { stale += 1 } })
  const result = await service.createLinks([
    'ftp://unsupported.test/a',
    'https://example.test/good',
    'https://example.test/conflict',
    'https://example.test/auth',
    'https://example.test/not-attempted',
  ].join('\n'), 'folder-1')

  assert.deepStrictEqual({
    total: result.total,
    attempted: result.attempted,
    succeeded: result.succeeded,
    failed: result.failed,
    unattemptedLines: result.unattemptedLines,
  }, { total: 5, attempted: 4, succeeded: 1, failed: 3, unattemptedLines: [5] })
  assert.deepStrictEqual(result.failedLines.map((entry) => entry.line), [1, 3, 4])
  assert.doesNotMatch(JSON.stringify(result), /secret\.example|example\.test\/auth/)
  assert.strictEqual(stale, 1)
  assert.deepStrictEqual(calls.map((call) => call.link), [
    'https://example.test/good',
    'https://example.test/conflict',
    'https://example.test/auth',
  ])
  assert.ok(calls.every((call) => call.parentId === 'folder-1'))
  assert.ok(calls.every((call) => call.options.expectedAuthEpoch === 7))
})

test('batch does not invalidate the index when every attempted item fails', async () => {
  let stale = 0
  const service = new OfflineTaskService({
    client: { offlineAdd: async () => { throw apiError(422) } },
    auth: { authEpoch: 1 },
    markStale: () => { stale += 1 },
  })
  const result = await service.createLinks('https://example.test/one\nhttps://example.test/two')
  assert.deepStrictEqual(
    { attempted: result.attempted, succeeded: result.succeeded, failed: result.failed },
    { attempted: 2, succeeded: 0, failed: 2 }
  )
  assert.strictEqual(stale, 0)
})

test('unknown, network, captcha and auth-session errors stop the batch', async () => {
  for (const code of ['api_network_error', 'captcha_cancelled', 'auth_session_changed', 'request_aborted', 'unknown']) {
    const error = new Error('failed')
    error.code = code
    const service = new OfflineTaskService({
      client: { offlineAdd: async () => { throw error } },
      auth: { authEpoch: 3 },
    })
    const result = await service.createLinks('https://example.test/one\nhttps://example.test/two')
    assert.deepStrictEqual(result.unattemptedLines, [2], code)
  }
})

test('active task reads delegate to the constrained client method without caller filters', async () => {
  const calls = []
  const service = new OfflineTaskService({
    auth: { authEpoch: 1 },
    client: {
      listActiveTasks(...args) {
        calls.push(args)
        return { tasks: [{ id: 'active-1', phase: 'PHASE_TYPE_RUNNING' }] }
      },
    },
  })

  assert.deepStrictEqual(await service.listActiveTasks(), {
    tasks: [{ id: 'active-1', phase: 'PHASE_TYPE_RUNNING' }],
  })
  assert.deepStrictEqual(calls, [[]])
})

test('linked cloud-file deletion invalidates the drive index only after a successful opt-in delete', async () => {
  let stale = 0
  const calls = []
  const service = new OfflineTaskService({
    auth: { authEpoch: 1 },
    client: {
      async deleteTask(...args) {
        calls.push(args)
        if (args[0] === 'fails') throw new Error('provider rejected deletion')
        return { deleted: 1 }
      },
    },
    markStale: () => { stale += 1 },
  })

  await service.deleteTask('record-only', { deleteFiles: false })
  await service.deleteTask('linked-file', { deleteFiles: true })
  await assert.rejects(() => service.deleteTask('fails', { deleteFiles: true }), /provider rejected deletion/)

  assert.deepStrictEqual(calls, [
    ['record-only', { deleteFiles: false }],
    ['linked-file', { deleteFiles: true }],
    ['fails', { deleteFiles: true }],
  ])
  assert.strictEqual(stale, 1)
})
