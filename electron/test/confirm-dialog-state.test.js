'use strict'

const test = require('node:test')
const assert = require('node:assert/strict')
const { createConfirmController, normalizeSpec } = require('../renderer/confirm-dialog-state')

test('a cancelled request resolves as not confirmed and reports every option as off', async () => {
  const controller = createConfirmController()
  const answer = controller.request({
    title: '确认删除任务？',
    options: [{ key: 'deleteCloudFile', label: '同时删除云盘内的文件' }],
  })
  assert.equal(controller.isPending(), true)
  controller.cancel()
  assert.deepEqual(await answer, { confirmed: false, options: { deleteCloudFile: false } })
  assert.equal(controller.isPending(), false)
})

test('linked destructive options always start unchecked and only opt in when toggled', async () => {
  const controller = createConfirmController()
  const answer = controller.request({
    title: '确认删除传输任务？',
    // A caller trying to pre-check a destructive option must not win.
    options: [{ key: 'deleteLocalFile', label: '同时删除本地文件', checked: true }],
  })
  assert.equal(controller.current().options[0].checked, false)
  assert.equal(controller.toggleOption('deleteLocalFile'), true)
  controller.confirm()
  assert.deepEqual(await answer, { confirmed: true, options: { deleteLocalFile: true } })
})

test('a second request while one is pending resolves null instead of stealing the answer', async () => {
  const controller = createConfirmController()
  const first = controller.request({ title: '清空回收站？' })
  const second = await controller.request({ title: '删除分享？' })
  assert.equal(second, null)
  assert.equal(controller.current().title, '清空回收站？')
  controller.confirm()
  assert.deepEqual(await first, { confirmed: true, options: {} })
})

test('confirm and cancel are inert with no pending request', () => {
  const controller = createConfirmController()
  assert.equal(controller.confirm(), false)
  assert.equal(controller.cancel(), false)
  assert.equal(controller.toggleOption('anything'), false)
  assert.equal(controller.current(), null)
})

test('onChange reports the open spec and then null once the request settles', async () => {
  const seen = []
  const controller = createConfirmController({ onChange: (spec) => seen.push(spec && spec.title) })
  const answer = controller.request({ title: '彻底删除？' })
  controller.confirm()
  await answer
  assert.deepEqual(seen, ['彻底删除？', null])
})

test('current() returns a copy so callers cannot mutate pending option state', async () => {
  const controller = createConfirmController()
  const answer = controller.request({
    title: '确认删除任务？',
    options: [{ key: 'deleteLocalFile', label: '同时删除本地文件' }],
  })
  const snapshot = controller.current()
  snapshot.options[0].checked = true
  controller.confirm()
  assert.deepEqual(await answer, { confirmed: true, options: { deleteLocalFile: false } })
})

test('normalizeSpec rejects an untitled spec and de-dupes option keys', () => {
  assert.equal(normalizeSpec({ body: 'no title' }), null)
  assert.equal(normalizeSpec(null), null)
  const spec = normalizeSpec({
    title: '删除',
    options: [
      { key: 'a', label: 'first' },
      { key: 'a', label: 'duplicate' },
      { key: '', label: 'dropped' },
    ],
  })
  assert.equal(spec.options.length, 1)
  assert.equal(spec.options[0].label, 'first')
  assert.equal(spec.danger, true)
  assert.equal(spec.confirmLabel, '确定')
})

test('an unknown option key cannot be toggled into the confirmed result', async () => {
  const controller = createConfirmController()
  const answer = controller.request({
    title: '删除分享？',
    options: [{ key: 'known', label: 'known' }],
  })
  assert.equal(controller.toggleOption('unknown'), false)
  controller.confirm()
  assert.deepEqual(await answer, { confirmed: true, options: { known: false } })
})
