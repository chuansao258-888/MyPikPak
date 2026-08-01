const test = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')

const bridge = fs.readFileSync(path.join(__dirname, '..', 'renderer', 'bridge.js'), 'utf8')
const index = fs.readFileSync(path.join(__dirname, '..', 'renderer', 'index.html'), 'utf8')
const services = fs.readFileSync(path.join(__dirname, '..', 'services', 'index.js'), 'utf8')

test('AC-040 uses one Set selection model with modifier and range semantics', () => {
  assert.match(bridge, /selection:\s*new Set\(\)/)
  assert.match(bridge, /event\.ctrlKey \|\| event\.metaKey/)
  assert.match(bridge, /event\.shiftKey/)
  assert.match(bridge, /event\.key\.toLowerCase\(\) === 'a'/)
  assert.doesNotMatch(bridge, /state\.selected\b/)
})

test('AC-041 exposes a count toolbar with clear and select-all actions', () => {
  assert.match(index, /id="selectionToolbar"/)
  assert.match(index, /id="selectionCount"/)
  assert.match(index, /data-selection-action="clear"/)
  assert.match(index, /data-selection-action="all"/)
})

test('AC-042 defines six batch client routes and invokes each as one operation', () => {
  for (const name of ['batchMove', 'batchCopy', 'batchStar', 'batchTrash', 'batchUntrash', 'batchDelete']) {
    assert.match(services, new RegExp(`${name}: bindResult`))
    assert.match(services, new RegExp(`client\\.${name}\\(`))
    assert.match(bridge, new RegExp(name))
  }
})

test('AC-043 confirmation wording derives from the exact selected count', () => {
  assert.match(bridge, /const count = ids\.length/)
  assert.match(bridge, /const count = ids\.length[\s\S]*(?:PikPakI18n|__i18nRuntime)\.t/)
})

test('AC-044 reports partial batch success and failed counts', () => {
  assert.match(bridge, /failedIds/)
  assert.match(bridge, /failedIds[\s\S]*(?:PikPakI18n|__i18nRuntime)\.t/)
  assert.match(bridge, /const failed = Math\.max\(failedByIds, failedByCount\)[\s\S]*if \(failed\) toast\(`\$\{success\}/)
  assert.match(bridge, /async function runBatchMutation[\s\S]*try \{\s*await reload\(\)/)
  assert.match(services, /requested: requestedIds\.length,\s*succeeded:/)
  assert.match(bridge, /value = await checked\(action\)[\s\S]*clearSelection\(false\)[\s\S]*await reload\(\)/)
})

test('AC-045 clears selection on navigation, mode changes, and search changes', () => {
  assert.ok((bridge.match(/clearSelection\(false\)/g) || []).length >= 4)
  assert.match(bridge, /function setMode\(/)
  assert.match(bridge, /function navigateToCrumb\(/)
  assert.match(bridge, /search\.oninput = \(\) => \{[\s\S]*clearSelection\(false\)/)
})

test('AC-046 context menus derive operations from the whole selected set', () => {
  assert.match(bridge, /const files = state\.selection\.has\(file\.id\) \? selectedItems\(\) : \[file\]/)
  assert.match(bridge, /const multi = files\.length > 1/)
  assert.match(bridge, /batchIdsFor\(file\)/)
})

test('AC-047 share creation passes every selected id', () => {
  assert.match(bridge, /files\.map\(\(file\) => file\.id\)/)
  assert.match(bridge, /invoke\('client', 'shareCreate', files\.map/)
})

test('AC-048 trash operations have dedicated batch restore and delete routes', () => {
  assert.match(bridge, /invoke\('client', 'batchUntrash', ids\)/)
  assert.match(bridge, /confirmBatchDelete\(file/)
})

test('AC-049 batch download loops local transfer routes and has no server batch-download route', () => {
  assert.match(bridge, /async function queueSelectedDownloads\(files\)/)
  assert.match(bridge, /for \(const file of items\)/)
  assert.match(bridge, /invoke\('transfers', 'downloadUrl'/)
  assert.match(bridge, /invoke\('transfers', 'downloadFolder'/)
  assert.match(bridge, /const folderResult = result\.value[\s\S]*folderResult\.queued[\s\S]*folderResult\.failedCount/)
  assert.match(bridge, /const folderFailed = Math\.max\(0, Number\(folderResult\.failedCount\) \|\| 0\)/)
  assert.match(bridge, /const result = await invoke\('transfers', 'downloadUrl'[\s\S]*queued \+= 1/)
  assert.doesNotMatch(bridge, /invoke\('transfers', 'downloadBatch'/)
})

test('AC-046 preserves a trash multi-selection when opening a selected row menu', () => {
  assert.match(bridge, /const more = e\.target\.closest\('\[data-more\]'\)[\s\S]*if \(more && state\.selection\.has\(file\.id\)\) renderSelectionToolbar\(\)[\s\S]*else handleFileSelection\(file, e, state\.trash\)/)
})

test('AC-044 counts DTO inconsistencies as failures instead of hiding them', () => {
  assert.match(bridge, /const failedByIds = Array\.isArray\(value && value\.failedIds\) \? value\.failedIds\.length : 0/)
  assert.match(bridge, /const failedByCount = Math\.max\(0, requested - succeeded\)/)
  assert.match(bridge, /const failed = Math\.max\(failedByIds, failedByCount\)/)
})

test('selection boundaries fail closed for empty ids, input Ctrl+A, and no Shift anchor', () => {
  assert.match(bridge, /function confirmBatchTrash\([\s\S]*const ids = batchIdsFor\(file\)[\s\S]*if \(!ids\.length\) return/)
  assert.match(bridge, /\['INPUT', 'TEXTAREA', 'SELECT'\]\.includes\(target\.tagName\)/)
  assert.match(bridge, /event\.shiftKey && state\.selectionAnchor/)
  assert.match(bridge, /new Set\(ids\.filter\(Boolean\)\)/)
})
