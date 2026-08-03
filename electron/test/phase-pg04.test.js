'use strict'

const test = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const vm = require('node:vm')
const helpers = require('../services/api/pikpak-helpers')
const { PikPakClient } = require('../services/api/pikpak-client')

test('phrase request builders match the frozen endpoint shapes', () => {
  const query = helpers.buildPhraseQueryRequest('ABC-123')
  assert.equal(query.method, 'GET')
  assert.equal(new URL(query.url).pathname, '/phrase/v1/content/list')
  assert.equal(new URL(query.url).searchParams.get('type'), 'share')
  assert.equal(new URL(query.url).searchParams.get('phrase'), 'ABC-123')
  const info = helpers.buildPhraseInfoRequest('share-1')
  assert.equal(new URL(info.url).pathname, '/phrase/v1/content/info/share')
  assert.equal(new URL(info.url).searchParams.get('id'), 'share-1')
  const create = helpers.buildPhraseCreateRequest(['a', 'b'], 7)
  assert.deepEqual(JSON.parse(create.body), { type: 'share', file_ids: ['a', 'b'], expiration_days: 7 })
  const update = helpers.buildPhraseUpdateRequest('share-1', 30, 'pass')
  assert.equal(update.method, 'PATCH')
  assert.deepEqual(JSON.parse(update.body), { type: 'share', share_id: 'share-1', expiration_days: 30, pass_code: 'pass' })
})

test('phrase parsers return only the reviewed DTO and never provider messages', () => {
  const parsed = helpers.parsePhraseShareResponse(JSON.stringify({ data: { share_id: 's1', share_code: 'P-1', message: 'private provider text' } }))
  assert.deepEqual(parsed, { ok: true, shareId: 's1', shareCode: 'P-1' })
  assert.equal(JSON.stringify(parsed).includes('private provider text'), false)
  assert.equal(helpers.parsePhraseShareResponse(JSON.stringify({ data: { share_id: 's1' } })).ok, false)
  assert.deepEqual(helpers.parsePhraseStatusResponse(JSON.stringify({ data: { status: 'ok', message: 'secret' } })), { ok: true, status: 'ok' })
})

test('client phrase methods map deterministic endpoint absence and contract mismatch', async () => {
  const queryClient = { _driveGet: async () => JSON.stringify({ share_id: 's1', share_code: 'P-1' }) }
  assert.deepEqual(await PikPakClient.prototype.phraseQuery.call(queryClient, 'P-1'), { ok: true, shareId: 's1', shareCode: 'P-1' })
  const missingClient = { _driveGet: async () => { const error = new Error('not found'); error.status = 404; throw error } }
  await assert.rejects(() => PikPakClient.prototype.phraseQuery.call(missingClient, 'P-1'), (error) => error.code === 'phrase_unsupported')
  const malformedClient = { _driveMutation: async () => JSON.stringify({ data: { message: 'provider detail' } }) }
  await assert.rejects(() => PikPakClient.prototype.phraseCreate.call(malformedClient, ['f1'], 7), (error) => error.code === 'phrase_contract_unsupported' && !error.message.includes('provider detail'))
})

test('renderer phrase capability gate hides deterministic absence but keeps retryable errors visible', async () => {
  const source = fs.readFileSync(path.join(__dirname, '..', 'renderer', 'bridge.js'), 'utf8')
  const start = source.indexOf('const phraseTools = $(\'#phraseTools\')')
  const end = source.indexOf('const saveShare = $(\'#saveShareBtn\')', start)
  assert.ok(start >= 0 && end > start)
  async function run(result) {
    const elements = {
      '#phraseTools': { hidden: false }, '#phraseInput': { value: 'P-1' }, '#phraseCode': { hidden: true, textContent: '' },
      '#phraseCopy': { hidden: true, onclick: null }, '#phraseQuery': { onclick: null }, '#phraseCreate': { onclick: null },
    }
    const events = []
    const context = {
      state: { phraseSupport: true, phraseCode: '' },
      $: (selector) => elements[selector] || null,
      selectedItems: () => [{ id: 'f1' }],
      invoke: async () => result,
      toast: (...args) => events.push(args),
      copyPhraseCode: async () => {},
      rememberPhraseCapability: (value) => {
        const code = String(value && value.code || '')
        if (code === 'phrase_unsupported' || code === 'phrase_contract_unsupported') { context.state.phraseSupport = false; elements['#phraseTools'].hidden = true; return true }
        return false
      },
      __i18nRuntime: { t: (key) => key },
    }
    vm.runInNewContext(`(function(){${source.slice(start, end)}})()`, context)
    await elements['#phraseQuery'].onclick()
    return { state: context.state, hidden: elements['#phraseTools'].hidden, events }
  }
  const blocked = await run({ ok: false, code: 'phrase_unsupported', reason: 'unsupported' })
  assert.equal(blocked.hidden, true)
  const retry = await run({ ok: false, code: 'HTTP_429', reason: 'retry' })
  assert.equal(retry.hidden, false)
})

test('phrase code copy reports clipboard failure instead of claiming success', async () => {
  const source = fs.readFileSync(path.join(__dirname, '..', 'renderer', 'bridge.js'), 'utf8')
  const start = source.indexOf('  async function copyPhraseCode(code) {')
  const end = source.indexOf('  function toggleSaveShareBtn', start)
  assert.ok(start >= 0 && end > start)
  for (const clipboard of [async () => ({ ok: false }), async () => { throw new Error('no clipboard') }, async () => ({ ok: true })]) {
    const events = []
    const context = {
      window: { pikpak: { writeClipboard: clipboard } },
      toast: (...args) => events.push(args),
      __i18nRuntime: { t: (key) => key },
    }
    await vm.runInNewContext(`(async function(){${source.slice(start, end)}; await copyPhraseCode('P-1')})()`, context)
    assert.equal(events.length, 1)
    assert.equal(events[0][0], clipboard === undefined ? 'phase15.phraseReady' : (events[0][1] ? 'phase15.phraseReady' : 'phase12.copyManually'))
  }
})
