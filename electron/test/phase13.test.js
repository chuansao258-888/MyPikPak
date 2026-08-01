const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const test = require('node:test')

test('decompress request shapes and parsers are bounded DTOs', () => {
  const h = require('../services/api/pikpak-helpers')
  assert.match(h.buildDecompressListRequest('f', '').url, /decompress\/v1\/list/)
  assert.match(h.buildDecompressProgressRequest('t').url, /task_id=t/)
  const list = h.parseDecompressListResponse(JSON.stringify({ entries: [{ name: 'a.txt', size: '12' }, { name: '' }] }))
  assert.equal(list.entries.length, 1); assert.equal(list.entries[0].size, 12)
  const progress = h.parseDecompressProgressResponse(JSON.stringify({ data: { state: 'RUNNING', percent: 50, secret: 'x' } }))
  assert.deepEqual(progress.value, { state: 'RUNNING', percent: 0.5, error: '' })
})

test('archive route has unsupported fallback and bounded entry selection UI', () => {
  const bridge = fs.readFileSync(path.join(__dirname, '..', 'renderer', 'bridge.js'), 'utf8')
  assert.match(bridge, /decompressList/)
  assert.match(bridge, /phase10\.archiveDownload/)
  assert.match(bridge, /data-decompress-index/)
  assert.match(bridge, /AbortController/)
  assert.match(bridge, /decompressGeneration/)
  assert.match(bridge, /decompressProgress/)
  assert.match(bridge, /decompressCancel/)
  const services = fs.readFileSync(path.join(__dirname, '..', 'services', 'index.js'), 'utf8')
  assert.match(services, /decompressRequests\.values\(\)/)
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
