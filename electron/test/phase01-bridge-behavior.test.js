'use strict'

const test = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const vm = require('node:vm')
const { createConfirmController } = require('../renderer/confirm-dialog-state')

const bridge = fs.readFileSync(path.join(__dirname, '..', 'renderer', 'bridge.js'), 'utf8')
const html = fs.readFileSync(path.join(__dirname, '..', 'renderer', 'index.html'), 'utf8')

function plain(value) {
  // Values created inside the VM have a different Array prototype. The actual
  // DTO shape, not its realm, is what this renderer-contract test asserts.
  return JSON.parse(JSON.stringify(value))
}

function bridgeSlice(startMarker, endMarker) {
  const start = bridge.indexOf(startMarker)
  const end = bridge.indexOf(endMarker, start)
  assert.ok(start >= 0 && end > start, `could not load bridge section: ${startMarker}`)
  return bridge.slice(start, end)
}

function loadTrashHarness(invoke) {
  const events = []
  const context = {
    module: { exports: {} },
    Set,
    String,
    Error,
    Promise,
    checked: async (call) => {
      const result = await call()
      if (!result || !result.ok) throw new Error((result && result.reason) || '请求失败')
      return result.value
    },
    invoke,
    __i18nRuntime: { t: (key) => require('../renderer/locales/zh-CN.json')[key] || '' },
    setBusy: (busy) => events.push(['busy', busy]),
    toast: (message, success = true) => events.push(['toast', message, success]),
    loadSearchIndexStatus: () => events.push(['index']),
    loadTrash: async () => { events.push(['reload']) },
  }
  const source = bridgeSlice('const TRASH_DELETE_BATCH = 100', 'async function loadTrash')
  vm.runInNewContext(`${source}\nmodule.exports = { collectAllTrashIds, emptyTrashCompletely }`, context, {
    filename: 'bridge-trash-clear.js',
  })
  return { ...context.module.exports, events }
}

function loadMutationHarness() {
  const events = []
  const context = {
    module: { exports: {} },
    Error,
    Promise,
    checked: async (call) => {
      const result = await call()
      if (!result || !result.ok) throw new Error((result && result.reason) || '请求失败')
      return result.value
    },
    setBusy: (busy) => events.push(['busy', busy]),
    toast: (message, success = true) => events.push(['toast', message, success]),
    loadSearchIndexStatus: () => events.push(['index']),
  }
  const source = bridgeSlice('async function runMutation', 'function patchStarredInMemory')
  vm.runInNewContext(`${source}\nmodule.exports = { runMutation }`, context, {
    filename: 'bridge-mutation.js',
  })
  return { ...context.module.exports, events }
}

function classList() {
  const values = new Set()
  return {
    add: (value) => values.add(value),
    remove: (value) => values.delete(value),
    toggle: (value, force) => {
      if (force) values.add(value)
      else values.delete(value)
      return !!force
    },
    contains: (value) => values.has(value),
  }
}

function loadConfirmHarness() {
  const document = { activeElement: null }
  const makeNode = (id) => ({
    id,
    classList: classList(),
    textContent: '',
    hidden: false,
    innerHTML: '',
    focus() { document.activeElement = this },
  })
  const nodes = Object.fromEntries(['dlg-confirm', 'confirmTitle', 'confirmBody', 'confirmAccept', 'confirmCancel', 'confirmOptions']
    .map((id) => [id, makeNode(id)]))
  const origin = makeNode('origin')
  document.activeElement = origin
  const context = {
    module: { exports: {} },
    document,
    createConfirmController,
    esc: (value) => String(value),
    $: (selector) => nodes[String(selector).replace(/^#/, '')] || null,
    $$: () => [],
  }
  const source = bridgeSlice('const confirmController = createConfirmController', 'function defaultCloudDestination')
  vm.runInNewContext(`${source}\nmodule.exports = { confirmController, confirmDestructive, withConfirm }`, context, {
    filename: 'bridge-confirm-dialog.js',
  })
  return { ...context.module.exports, document, origin, nodes }
}

test('trash clear discovers three pages before its first destructive request', async () => {
  const calls = []
  const pages = {
    '': { files: [{ id: 'a' }], nextPageToken: 'one' },
    one: { files: [{ id: 'b' }], nextPageToken: 'two' },
    two: { files: [{ id: 'c' }], nextPageToken: '' },
  }
  const harness = loadTrashHarness(async (scope, method, argument) => {
    calls.push([scope, method, argument])
    if (method === 'listTrash') return { ok: true, value: pages[argument] }
    if (method === 'deleteFiles') return { ok: true, value: { deleted: argument.length } }
    throw new Error(`unexpected ${method}`)
  })

  await harness.emptyTrashCompletely()

  assert.deepEqual(plain(calls), [
    ['client', 'listTrash', ''],
    ['client', 'listTrash', 'one'],
    ['client', 'listTrash', 'two'],
    ['client', 'deleteFiles', ['a', 'b', 'c']],
  ])
  assert.deepEqual(harness.events, [
    ['busy', true],
    ['toast', '已清空回收站（3 项）', true],
    ['index'],
    ['busy', false],
    ['reload'],
  ])
})

test('trash clear fails before deletion when its second discovery page fails', async () => {
  const calls = []
  const harness = loadTrashHarness(async (_scope, method, argument) => {
    calls.push([method, argument])
    if (method !== 'listTrash') return { ok: true, value: {} }
    if (!argument) return { ok: true, value: { files: [{ id: 'a' }], nextPageToken: 'two' } }
    return { ok: false, reason: '第二页读取失败' }
  })

  await harness.emptyTrashCompletely()

  assert.deepEqual(calls, [['listTrash', ''], ['listTrash', 'two']])
  assert.ok(harness.events.some((event) => event[0] === 'toast' && event[1] === '清空回收站失败：第二页读取失败' && event[2] === false))
  assert.equal(harness.events.some((event) => event[0] === 'toast' && event[1].includes('已清空回收站')), false)
})

test('trash clear fails closed on a repeated page token and sends no delete', async () => {
  const calls = []
  const harness = loadTrashHarness(async (_scope, method, argument) => {
    calls.push([method, argument])
    if (method === 'listTrash' && !argument) return { ok: true, value: { files: [{ id: 'a' }], nextPageToken: 'loop' } }
    if (method === 'listTrash') return { ok: true, value: { files: [{ id: 'b' }], nextPageToken: 'loop' } }
    throw new Error('delete must not happen')
  })

  await harness.emptyTrashCompletely()

  assert.deepEqual(calls, [['listTrash', ''], ['listTrash', 'loop']])
  assert.ok(harness.events.some((event) => event[0] === 'toast' && event[1] === '清空回收站失败：回收站分页令牌重复' && event[2] === false))
})

test('trash clear reports only successfully acknowledged batches on a later delete failure', async () => {
  const ids = Array.from({ length: 101 }, (_, index) => ({ id: `id-${index}` }))
  const deletes = []
  const harness = loadTrashHarness(async (_scope, method, argument) => {
    if (method === 'listTrash') return { ok: true, value: { files: ids, nextPageToken: '' } }
    if (method === 'deleteFiles') {
      deletes.push(argument)
      return deletes.length === 1
        ? { ok: true, value: { deleted: argument.length } }
        : { ok: false, reason: '第二批删除失败' }
    }
    throw new Error(`unexpected ${method}`)
  })

  await harness.emptyTrashCompletely()

  assert.deepEqual(deletes.map((batch) => batch.length), [100, 1])
  assert.ok(harness.events.some((event) => event[0] === 'toast' && event[1] === '已删除 100 项后失败：第二批删除失败' && event[2] === false))
  assert.equal(harness.events.some((event) => event[0] === 'toast' && event[1].includes('已清空回收站')), false)
})

test('cloud task deletion opts into one task-list refresh when the mutation fails', async () => {
  const handler = bridgeSlice('$$(\'[data-delete-task\]', 'function renderShares')
  assert.match(handler, /reloadOnFailure: loadTasks/)

  const harness = loadMutationHarness()
  let successReloads = 0
  let failureReloads = 0
  const result = await harness.runMutation(
    async () => { throw new Error('云任务删除失败') },
    async () => { successReloads += 1 },
    '已删除任务',
    { reloadOnFailure: async () => { failureReloads += 1 } }
  )

  assert.equal(result, null)
  assert.equal(successReloads, 0)
  assert.equal(failureReloads, 1)
  assert.deepEqual(harness.events, [
    ['busy', true],
    ['busy', false],
    ['toast', '云任务删除失败', false],
  ])
})

test('cloud task deletion success keeps the normal single reload', async () => {
  const harness = loadMutationHarness()
  let successReloads = 0
  let failureReloads = 0
  const result = await harness.runMutation(
    async () => ({ ok: true, value: { deleted: 1 } }),
    async () => { successReloads += 1 },
    '已删除任务',
    { reloadOnFailure: async () => { failureReloads += 1 } }
  )

  assert.deepEqual(result, { deleted: 1 })
  assert.equal(successReloads, 1)
  assert.equal(failureReloads, 0)
  assert.deepEqual(harness.events, [
    ['busy', true],
    ['toast', '已删除任务', true],
    ['index'],
    ['busy', false],
  ])
})

test('runMutation keeps the existing no-refresh default when no failure hook is supplied', async () => {
  const harness = loadMutationHarness()
  let reloads = 0
  const result = await harness.runMutation(
    async () => { throw new Error('普通变更失败') },
    async () => { reloads += 1 },
    '已完成普通变更'
  )

  assert.equal(result, null)
  assert.equal(reloads, 0)
  assert.deepEqual(harness.events, [
    ['busy', true],
    ['busy', false],
    ['toast', '普通变更失败', false],
  ])
})

test('actual bridge confirmation gate blocks its action until confirm and restores focus after cancel', async () => {
  const harness = loadConfirmHarness()
  let calls = 0
  const cancelled = harness.withConfirm({ title: '删除' }, () => { calls += 1 })
  assert.equal(calls, 0)
  assert.equal(harness.document.activeElement, harness.nodes.confirmAccept)
  assert.equal(harness.nodes.confirmAccept.classList.contains('danger'), true)
  harness.confirmController.cancel()
  await cancelled
  assert.equal(calls, 0)
  assert.equal(harness.document.activeElement, harness.origin)

  const confirmed = harness.withConfirm({ title: '删除', danger: false }, () => { calls += 1 })
  assert.equal(harness.nodes.confirmAccept.classList.contains('danger'), false)
  harness.confirmController.confirm()
  await confirmed
  assert.equal(calls, 1)
})

test('danger confirmation styling overrides the primary accent style', () => {
  assert.match(html, /\.btn\.danger\{background:var\(--danger\);border-color:var\(--danger\);color:#fff/)
  assert.ok(html.indexOf('.btn.danger') > html.indexOf('.btn.primary'))
})
