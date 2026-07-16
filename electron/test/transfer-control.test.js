'use strict'

const test = require('node:test')
const assert = require('node:assert/strict')
const { createTransferControlRunner } = require('../renderer/transfer-control')

function deferred() {
  let resolve
  let reject
  const promise = new Promise((resolvePromise, rejectPromise) => {
    resolve = resolvePromise
    reject = rejectPromise
  })
  return { promise, resolve, reject }
}

test('transfer control stays row-local and synchronizes after an early delta', async () => {
  const events = []
  const response = deferred()
  const runner = createTransferControlRunner({
    execute: async (method, id) => {
      events.push(`execute:${method}:${id}`)
      events.push('delta:paused')
      await response.promise
    },
    synchronize: async () => events.push('synchronize'),
    onPendingChange: (id, pending) => events.push(`pending:${id}:${pending}`),
    onSuccess: (message) => events.push(`success:${message}`),
  })

  const running = runner.run('pause', 'download-1', '已暂停传输')
  await Promise.resolve()
  assert.strictEqual(runner.isPending('download-1'), true)
  assert.deepStrictEqual(events, [
    'pending:download-1:true',
    'execute:pause:download-1',
    'delta:paused',
  ])
  response.resolve()
  assert.strictEqual(await running, true)
  assert.deepStrictEqual(events.slice(3), [
    'synchronize',
    'success:已暂停传输',
    'pending:download-1:false',
  ])
  assert.strictEqual(runner.isPending('download-1'), false)
})

test('transfer control blocks duplicate commands for one upload', async () => {
  const response = deferred()
  let calls = 0
  const runner = createTransferControlRunner({
    execute: async () => { calls += 1; await response.promise },
  })
  const first = runner.run('cancel', 'upload-1', '已取消传输')
  await Promise.resolve()
  assert.strictEqual(await runner.run('cancel', 'upload-1', '已取消传输'), false)
  assert.strictEqual(calls, 1)
  response.resolve()
  assert.strictEqual(await first, true)
})

test('failed transfer control restores the row and skips synchronization', async () => {
  const events = []
  const runner = createTransferControlRunner({
    execute: async () => { throw new Error('pause rejected') },
    synchronize: async () => events.push('synchronize'),
    onPendingChange: (_id, pending) => events.push(`pending:${pending}`),
    onError: (error) => events.push(`error:${error.message}`),
  })
  assert.strictEqual(await runner.run('pause', 'download-2', '已暂停传输'), false)
  assert.deepStrictEqual(events, ['pending:true', 'error:pause rejected', 'pending:false'])
  assert.strictEqual(runner.isPending('download-2'), false)
})

test('successful control remains successful when projection refresh fails', async () => {
  const events = []
  const runner = createTransferControlRunner({
    execute: async () => events.push('execute'),
    synchronize: async () => { events.push('synchronize'); throw new Error('snapshot failed') },
    onSuccess: () => events.push('success'),
    onError: () => events.push('control-error'),
    onRefreshError: (error, message) => events.push(`refresh-error:${message}:${error.message}`),
  })
  assert.strictEqual(await runner.run('resume', 'upload-2', '已继续传输'), true)
  assert.deepStrictEqual(events, [
    'execute',
    'synchronize',
    'refresh-error:已继续传输:snapshot failed',
  ])
  assert.strictEqual(runner.hasPending(), false)
})

test('transfer control validates method and id before invoking', async () => {
  let calls = 0
  const runner = createTransferControlRunner({ execute: async () => { calls += 1 } })
  assert.strictEqual(await runner.run('delete', 'download-1', ''), false)
  assert.strictEqual(await runner.run('pause', '', ''), false)
  assert.strictEqual(calls, 0)
})
