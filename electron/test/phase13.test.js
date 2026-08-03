const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const test = require('node:test')
const vm = require('node:vm')
const { buildServices } = require('../services')

const bridgeSource = fs.readFileSync(path.join(__dirname, '..', 'renderer', 'bridge.js'), 'utf8')

const tick = () => new Promise((resolve) => setImmediate(resolve))

test('decompression legacy route is absent from product surface and service registry', () => {
  const needle = ['decompress', 'File'].join('')
  const roots = ['main', 'preload', 'renderer', 'services', 'test'].map((name) => path.join(__dirname, '..', name))
  const files = []
  const walk = (dir) => {
    for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
      const full = path.join(dir, entry.name)
      if (entry.isDirectory()) walk(full)
      else if (/\.(?:js|html)$/.test(entry.name)) files.push(full)
    }
  }
  roots.forEach(walk)
  for (const file of files) assert.equal(fs.readFileSync(file, 'utf8').includes(needle), false, file)
  const services = buildServices({
    tokenStore: { load: () => null, save() {}, clear() {} },
    settingsStore: { deviceId: () => 'wdi10.test', preferences: () => ({}) },
    fileIndex: { upsert() {}, cacheStats: () => ({ indexBytes: 0, thumbnailBytes: 0, totalBytes: 0 }) },
    transferManager: { listSnapshots: () => [], on() {}, dispose() {} },
    globalFileIndexer: { sessionChanged() {}, status: () => ({}) },
  })
  assert.equal(Object.prototype.hasOwnProperty.call(services.cloud, needle), false)
})

function loadOpenFileHarness(responseFor) {
  const start = bridgeSource.indexOf('  function openFile(file) {')
  const end = bridgeSource.indexOf('  async function showFileDetails', start)
  assert.ok(start >= 0 && end > start)
  const nodes = {
    '#decompressEntries': { innerHTML: '' },
    '#decompressStatus': { textContent: '' },
    '#decompressStart': { onclick: null },
  }
  const selected = [{ dataset: { decompressIndex: '0' } }]
  const calls = []
  const dialogs = []
  const queues = []
  const toasts = []
  const context = {
    module: { exports: {} }, Promise, Error, AbortController,
    state: { mode: 'files', parentId: 'destination', decompressGeneration: 0, decompressController: null, decompressRequestId: '' },
    $: (selector) => nodes[selector] || null,
    $$: (selector) => selector === '[data-decompress-index]:checked' ? selected : [],
    invoke: async (scope, method, ...args) => {
      calls.push([scope, method, ...args])
      return typeof responseFor === 'function' ? responseFor(scope, method, ...args) : responseFor
    },
    isFolder: (file) => file.kind === 'drive#folder',
    isImage: () => false,
    isVideo: () => false,
    isArchive: (file) => /\.zip$/i.test(file.name),
    queueDownload: (file) => queues.push(file),
    openDialog: (id) => dialogs.push(id),
    toast: (message, success = true) => toasts.push([message, success]),
    esc: (value) => String(value),
    __i18nRuntime: { t: (key) => key },
  }
  vm.runInNewContext(`${bridgeSource.slice(start, end)}\nmodule.exports = { openFile }`, context)
  return { ...context.module.exports, nodes, calls, dialogs, queues, toasts, state: context.state }
}

test('decompress request shapes and parsers are bounded DTOs', () => {
  const h = require('../services/api/pikpak-helpers')
  assert.match(h.buildDecompressListRequest('f', '').url, /decompress\/v1\/list/)
  assert.match(h.buildDecompressProgressRequest('t').url, /task_id=t/)
  const list = h.parseDecompressListResponse(JSON.stringify({ entries: [{ name: 'a.txt', size: '12' }, { name: '' }] }))
  assert.equal(list.entries.length, 1); assert.equal(list.entries[0].size, 12)
  const progress = h.parseDecompressProgressResponse(JSON.stringify({ data: { state: 'RUNNING', percent: 50, secret: 'x' } }))
  assert.deepEqual(progress.value, { state: 'RUNNING', percent: 0.5, error: '' })
})

test('archive opening executes list, selection, start, and progress routes', async () => {
  const harness = loadOpenFileHarness((_scope, method) => {
    if (method === 'decompressList') return { ok: true, value: { entries: [{ index: 0, name: 'a.txt' }, { index: 1, name: 'b.txt' }] } }
    if (method === 'decompressStart') return { ok: true, value: { taskId: 'task-1' } }
    if (method === 'decompressProgress') return { ok: true, value: { state: 'COMPLETE', percent: 1 } }
    throw new Error(`unexpected ${method}`)
  })
  await harness.openFile({ id: 'archive-1', name: 'archive.zip', kind: 'drive#file' })
  await tick()
  assert.deepEqual(harness.dialogs, ['dlg-decompress'])
  assert.match(harness.nodes['#decompressEntries'].innerHTML, /data-decompress-index="0"/)
  await harness.nodes['#decompressStart'].onclick()
  assert.deepEqual(harness.calls.map((call) => call.slice(0, 2)), [
    ['cloud', 'decompressList'], ['cloud', 'decompressStart'], ['cloud', 'decompressProgress'],
  ])
  assert.deepEqual(harness.calls[1].slice(2), ['archive-1', [0], 'destination'])
  assert.deepEqual(harness.toasts, [['phase13.started', true]])
})

test('unsupported archive opening falls back to download and never opens a half dialog', async () => {
  const harness = loadOpenFileHarness(() => ({ ok: false, reason: 'decompress_unsupported' }))
  await harness.openFile({ id: 'archive-2', name: 'archive.zip', kind: 'drive#file' })
  await tick()
  assert.deepEqual(harness.dialogs, [])
  assert.deepEqual(harness.queues.map((file) => file.id), ['archive-2'])
  assert.deepEqual(harness.toasts, [['phase10.archiveDownload', true]])
})

test('stale archive list responses are discarded by the generation guard', async () => {
  const pending = []
  const harness = loadOpenFileHarness((_scope, method) => method === 'decompressList'
    ? new Promise((resolve) => pending.push(resolve))
    : { ok: false })
  const file = { id: 'archive', name: 'archive.zip', kind: 'drive#file' }
  await harness.openFile(file)
  await harness.openFile(file)
  pending[1]({ ok: true, value: { entries: [] } })
  await tick()
  pending[0]({ ok: true, value: { entries: [] } })
  await tick()
  assert.equal(harness.dialogs.length, 1)
})

test('closing the decompression dialog aborts the local request and sends cancel', () => {
  const start = bridgeSource.indexOf(' function closeDialogs()')
  const end = bridgeSource.indexOf('  // Every destructive action', start)
  assert.ok(start >= 0 && end > start)
  let aborted = 0
  const cancelled = []
  const overlays = [{ classList: { remove: () => {} } }]
  const context = {
    module: { exports: {} },
    confirmController: { isPending: () => false },
    downloadConfirmPending: null,
    state: { decompressGeneration: 3, decompressRequestId: 'req-1', decompressController: { abort: () => { aborted += 1 } } },
    settleDownloadConfirmation: () => assert.fail('download confirmation should not be touched'),
    invoke: (...args) => { cancelled.push(args); return Promise.resolve({ ok: true }) },
    $$: (selector) => selector === '.overlay' ? overlays : [],
  }
  vm.runInNewContext(`${bridgeSource.slice(start, end)}\nmodule.exports = { closeDialogs }`, context)
  context.module.exports.closeDialogs()
  assert.equal(aborted, 1)
  assert.deepEqual(cancelled, [['cloud', 'decompressCancel', 'req-1']])
  assert.equal(context.state.decompressController, null)
})

test('decompress poll stops at terminal state and enforces budget', async () => {
  const { DecompressService } = require('../services/cloud/decompress-service')
  let calls = 0
  const service = new DecompressService({ client: { decompressProgress: async () => (++calls < 2 ? { state: 'RUNNING', percent: 0.1 } : { state: 'COMPLETE', percent: 1 }) }, sleep: async () => {} })
  assert.equal((await service.poll('t')).state, 'COMPLETE'); assert.equal(calls, 2)
  const limited = new DecompressService({ client: { decompressProgress: async () => ({ state: 'RUNNING', percent: 0 }) }, sleep: async () => {} })
  limited.maxPolls = 2
  assert.equal((await limited.poll('t')).code, 'decompress_budget_exceeded')
})
