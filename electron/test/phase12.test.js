const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const test = require('node:test')
const vm = require('node:vm')

const bridgeSource = fs.readFileSync(path.join(__dirname, '..', 'renderer', 'bridge.js'), 'utf8')

test('share expiry selector exposes one, seven, thirty, and permanent options', () => {
  const html = fs.readFileSync(path.join(__dirname, '..', 'renderer', 'index.html'), 'utf8')
  const start = html.indexOf('<select id="shExpire"')
  const end = html.indexOf('</select>', start)
  assert.ok(start >= 0 && end > start)
  const selector = html.slice(start, end)
  assert.deepEqual([...selector.matchAll(/<option\s+value="([^"]+)"/g)].map((match) => match[1]), ['1', '7', '30', '0', 'custom'])
  assert.match(selector, /value="7"\s+selected/)
})

test('share update disables password and share parser exposes lifecycle fields', () => {
  const helpers = require('../services/api/pikpak-helpers')
  const request = helpers.buildShareUpdateRequest('share-1', '')
  assert.equal(request.method, 'PATCH')
  assert.deepEqual(JSON.parse(request.body), { share_id: 'share-1', pass_code_option: 'NOT_REQUIRED' })
  const parsed = helpers.parseShareListResponse(JSON.stringify({ shares: [{ id: 's', created_time: '2026-01-01', view_count: 3 }] }))
  assert.equal(parsed.shares[0].viewCount, 3)
  const epoch = helpers.parseShareListResponse(JSON.stringify({ shares: [{ id: 'e', expire_time: '4102444800' }] }))
  assert.match(epoch.shares[0].expireTime, /^2100-/)
})

async function runShareCreation({ clipboard, response = { ok: true, value: { url: 'https://share.example/link' } }, expire = '7', custom = '' } = {}) {
  const mutationStart = bridgeSource.indexOf('async function runMutation')
  const mutationEnd = bridgeSource.indexOf('async function runBatchMutation', mutationStart)
  const handlerStart = bridgeSource.indexOf("const shareCreate = $('#shCreate')")
  const handlerEnd = bridgeSource.indexOf("$$('[data-selection-action]", handlerStart)
  assert.ok(mutationStart >= 0 && mutationEnd > mutationStart && handlerStart >= 0 && handlerEnd > handlerStart)
  const button = { onclick: null }
  const fields = {
    '#shCreate': button,
    '#shPass': { value: '' },
    '#shExpire': { value: expire, onchange: null },
    '#shExpireCustom': { value: custom, hidden: true },
  }
  const events = []
  const calls = []
  const context = {
    module: { exports: {} }, Promise, Error,
    window: clipboard === undefined ? { pikpak: {} } : { pikpak: { writeClipboard: clipboard } },
    $: (selector) => fields[selector] || null,
    $$: () => [],
    selectedItems: () => [{ id: 'file-1' }],
    closeDialogs: () => events.push(['close']),
    setBusy: (busy) => events.push(['busy', busy]),
    loadSearchIndexStatus: () => events.push(['index']),
    loadShares: async () => events.push(['reload']),
    toast: (message, success = true) => events.push(['toast', message, success]),
    invoke: async (...args) => { calls.push(args); return response },
    checked: async (call) => {
      const result = await call()
      if (!result || !result.ok) throw new Error((result && result.reason) || 'request failed')
      return result.value
    },
    __i18nRuntime: { t: (key) => ({
      'phase12.copyManually': '请手动复制',
      'copy.f357b70b0452': '分享已创建',
    }[key] || key) },
  }
  vm.runInNewContext(
    `${bridgeSource.slice(mutationStart, mutationEnd)}\nfunction bindShare() { ${bridgeSource.slice(handlerStart, handlerEnd)} }\nmodule.exports = { bindShare }`,
    context
  )
  context.module.exports.bindShare()
  await button.onclick()
  await new Promise((resolve) => setImmediate(resolve))
  events.calls = calls
  return events
}

test('share creation turns clipboard false, throw, and missing bridge into manual-copy failure', async () => {
  for (const clipboard of [
    async () => ({ ok: false }),
    async () => { throw new Error('clipboard unavailable') },
    undefined,
  ]) {
    const events = await runShareCreation({ clipboard })
    assert.equal(events.filter((event) => event[0] === 'reload').length, 1)
    assert.equal(events.filter((event) => event[0] === 'toast' && event[1] === '请手动复制' && event[2] === false).length, 1)
    assert.equal(events.some((event) => event[0] === 'toast' && event[1] === '分享已创建' && event[2] === true), false)
  }
})

test('share creation reports one success when clipboard succeeds and tolerates missing value', async () => {
  const successEvents = await runShareCreation({ clipboard: async () => ({ ok: true }) })
  assert.equal(successEvents.filter((event) => event[0] === 'toast' && event[1] === '分享已创建' && event[2] === true).length, 1)
  assert.equal(successEvents.some((event) => event[0] === 'toast' && event[1] === '请手动复制'), false)

  const missingValueEvents = await runShareCreation({ clipboard: async () => ({ ok: false }), response: { ok: true } })
  assert.equal(missingValueEvents.filter((event) => event[0] === 'toast').length, 1)
})

test('custom share expiry validates in the renderer and sends only bounded integers', async () => {
  const valid = await runShareCreation({ clipboard: async () => ({ ok: true }), expire: 'custom', custom: '365' })
  assert.equal(valid.calls.length, 1)
  assert.equal(valid.calls[0][4], 365)
  const invalid = await runShareCreation({ clipboard: async () => ({ ok: true }), expire: 'custom', custom: '1.5' })
  assert.equal(invalid.calls.length, 0)
  assert.equal(invalid.some((event) => event[0] === 'toast' && event[2] === false), true)
  const zero = await runShareCreation({ clipboard: async () => ({ ok: true }), expire: 'custom', custom: '0' })
  assert.equal(zero.calls.length, 0)
})
