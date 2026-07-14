const test = require('node:test')
const assert = require('node:assert/strict')

const {
  classifyCloudTask,
  buildTransferCenterModel,
  mergeActiveCloudSnapshot,
  visibleTransferRows,
  nextTransferRowLimit,
} = require('../renderer/transfer-center-state')

test('cloud tasks use exact disjoint phase partitions with a counted safe fallback', () => {
  const phases = [
    ['PHASE_TYPE_UNKNOW', 'active'],
    ['PHASE_TYPE_PENDING', 'active'],
    ['PHASE_TYPE_RUNNING', 'active'],
    ['PHASE_TYPE_PAUSED', 'active'],
    ['PHASE_TYPE_ERROR', 'failed'],
    ['PHASE_TYPE_COMPLETE', 'completed'],
    ['', 'active'],
    ['unexpected-provider-phase', 'active'],
  ]
  for (const [phase, expected] of phases) {
    assert.strictEqual(classifyCloudTask({ phase }), expected, phase || '<empty>')
  }
})

test('transfer center groups correct owners and keeps list counts consistent', () => {
  const tasks = [
    { id: 'cloud-running', name: 'Running', phase: 'PHASE_TYPE_RUNNING', progress: 0.5, size: 10 },
    { id: 'cloud-fallback', name: 'Fallback', phase: '', progress: 0, size: 20 },
    { id: 'cloud-failed', name: 'Failed', phase: 'PHASE_TYPE_ERROR', size: 30 },
    { id: 'cloud-done', name: 'Done', phase: 'PHASE_TYPE_COMPLETE', size: 40 },
    null,
  ]
  const transfers = [
    { id: 'up-running', name: 'Up running', direction: 'up', state: 'running', total: 50 },
    { id: 'up-failed', name: 'Up failed', direction: 'up', state: 'failed', total: 60 },
    { id: 'up-canceled', name: 'Up canceled', direction: 'up', state: 'canceled', total: 70 },
    { id: 'up-done', name: 'Up done', direction: 'up', state: 'finished', total: 80 },
    { id: 'down-running', name: 'Down running', direction: 'down', state: 'running', total: 90 },
    { id: 'down-done', name: 'Down done', direction: 'down', state: 'finished', total: 100 },
  ]
  const taskCopy = structuredClone(tasks)
  const transferCopy = structuredClone(transfers)

  const model = buildTransferCenterModel(tasks, transfers)

  assert.deepStrictEqual(model.cloud.map((item) => item.id), ['cloud-running', 'cloud-fallback'])
  assert.deepStrictEqual(model.cloudFailed.map((item) => item.id), ['cloud-failed'])
  assert.deepStrictEqual(model.upload.map((item) => item.id), ['up-running', 'up-failed'])
  assert.deepStrictEqual(model.completed.map((item) => [item.id, item.source, item.total]), [
    ['cloud-done', '云下载', 40],
    ['up-done', '本地上传', 80],
    ['down-done', '本地下载', 100],
  ])
  assert.deepStrictEqual(model.counts, { cloud: 2, upload: 1, completed: 3, chip: 3, cloudFailed: 1 })
  assert.deepStrictEqual(tasks, taskCopy)
  assert.deepStrictEqual(transfers, transferCopy)
})

test('visible transfer rows stay in a 100-row window and load in bounded steps', () => {
  const rows = Array.from({ length: 250 }, (_value, index) => ({ id: String(index + 1) }))

  assert.deepStrictEqual(visibleTransferRows(rows, 100), {
    rows: rows.slice(0, 100),
    total: 250,
    visible: 100,
    hasMore: true,
  })
  assert.strictEqual(nextTransferRowLimit(100, rows.length), 200)
  assert.strictEqual(nextTransferRowLimit(200, rows.length), 250)
  assert.strictEqual(nextTransferRowLimit(250, rows.length), 250)
  assert.strictEqual(visibleTransferRows(rows.slice(0, 101), 100).visible, 100)
  assert.strictEqual(visibleTransferRows(rows.slice(0, 100), 100).hasMore, false)
  assert.strictEqual(visibleTransferRows([], 100).visible, 0)
})

test('active cloud refresh replaces the live partition and retains completed history', () => {
  const completed = { id: 'done-1', phase: 'PHASE_TYPE_COMPLETE' }
  const result = mergeActiveCloudSnapshot([
    { id: 'run-1', phase: 'PHASE_TYPE_RUNNING' },
    { id: 'error-1', phase: 'PHASE_TYPE_ERROR' },
    completed,
  ], [
    { id: 'run-1', phase: 'PHASE_TYPE_PAUSED' },
    { id: 'error-2', phase: 'PHASE_TYPE_ERROR' },
    { id: 'error-2', phase: 'PHASE_TYPE_ERROR' },
  ])

  assert.deepStrictEqual(result, {
    tasks: [
      { id: 'run-1', phase: 'PHASE_TYPE_PAUSED' },
      { id: 'error-2', phase: 'PHASE_TYPE_ERROR' },
      completed,
    ],
    disappeared: true,
  })
})
