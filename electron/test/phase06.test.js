const test = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')

const bridge = fs.readFileSync(path.join(__dirname, '..', 'renderer', 'bridge.js'), 'utf8')
const services = fs.readFileSync(path.join(__dirname, '..', 'services', 'index.js'), 'utf8')
const plan = fs.readFileSync(path.join(__dirname, '..', '..', 'docs', 'plans', 'official-parity-phase06.md'), 'utf8')

test('phase06 bridge reloads from page one when sort changes and passes options on every file page', () => {
  assert.match(bridge, /state\.folderViews\.delete\(folderViewKey\(state\.parentId\)\)/)
  assert.match(bridge, /loadFiles\(\{ force: true, resetScroll: true \}\)/)
  assert.match(bridge, /invoke\('client', 'listFiles', parentId, pageToken, sort\)/)
  assert.match(bridge, /listFilesForSort\(parentId, pageToken\)/)
  assert.match(bridge, /serverSortSupport: new Map\(\)/)
  assert.match(services, /client\.listFiles\(parentId, pageToken, options\)/)
})

test('phase06 unsupported fallback is explicit and does not classify retryable failures', () => {
  assert.match(bridge, /\[400, 404, 405, 422\]\.includes\(Number\(error\.status\)\)/)
  assert.match(bridge, /api_http_\(400\|404\|405\|422\)/)
  assert.match(bridge, /serverSortSupport\.set\(order, false\)[\s\S]*(?:PikPakI18n|__i18nRuntime)\.t/)
  assert.match(bridge, /state\.serverSortSupport\.set\(order, false\)/)
})

test('phase06 plan has six unique ACs and an exact DoD count', () => {
  const ids = [...plan.matchAll(/^\| (AC-05[0-5]) \|/gm)].map((match) => match[1])
  assert.deepStrictEqual(ids, ['AC-050', 'AC-051', 'AC-052', 'AC-053', 'AC-054', 'AC-055'])
  assert.match(plan, /共 6 条 AC，6 个唯一 ID，Primary AUTO 6 \/ MANUAL 0/)
  assert.match(plan, /DoD：\*\*6 条 AC\*\*（AC-050\.\.055）/)
})
