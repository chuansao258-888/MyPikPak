const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const test = require('node:test')
const { IncomingIntentQueue, normalizeMagnet, magnetFromArgv } = require('../services/app/incoming-intent-queue')
const { CloudTaskWatcher } = require('../services/cloud/cloud-task-watcher')
const { sourceFolderName, normalizePlayerWindowSize } = require('../main/app-integrations')
const { createClipboardMagnetDetector } = require('../main/clipboard-magnet-detector')
const { createTransferPowerPolicy } = require('../main/transfer-power-policy')
const { SettingsStore } = require('../services/persistence/settings-store')

test('settings store persists Phase 09 preferences and rejects invalid BT values', () => {
  const file = path.join(fs.mkdtempSync(path.join(require('node:os').tmpdir(), 'phase09-')), 'settings.json')
  const store = new SettingsStore(file)
  store.setPreferences({ clipboardMagnetDetect: false, preventSleepDuringTransfer: true, separateAppFolders: true, btSubfolderFilter: 'smart', playerWindowSize: 'large' })
  assert.deepEqual(store.preferences(), { ...store.preferences(), clipboardMagnetDetect: false, preventSleepDuringTransfer: true, separateAppFolders: true, btSubfolderFilter: 'smart', playerWindowSize: 'large' })
  assert.equal(store.setPreference('btSubfolderFilter', 'bad').btSubfolderFilter, 'off')
})

test('magnet intent queue validates, deduplicates, and never stores paths', () => {
  assert.match(normalizeMagnet('magnet:?xt=urn:btih:ABC123'), /^magnet:/)
  assert.equal(normalizeMagnet('C:\\Downloads\\x.torrent'), '')
  assert.equal(magnetFromArgv(['app', 'C:\\Downloads\\x.torrent']), 'C:\\Downloads\\x.torrent')
  const queue = new IncomingIntentQueue()
  assert.equal(queue.add('magnet:?xt=urn:btih:ABC123'), true)
  assert.equal(queue.add('magnet:?xt=urn:btih:ABC123'), false)
  assert.equal(queue.size, 1)
  assert.deepEqual(queue.drain(), ['magnet:?xt=urn:btih:ABC123'])
})

test('source folders and player sizes are bounded by explicit mappings', () => {
  assert.equal(sourceFolderName('Telegram'), 'My Telegram')
  assert.equal(sourceFolderName('unknown-provider'), 'My PikPak')
  assert.deepEqual(normalizePlayerWindowSize('small'), { width: 960, height: 600 })
  assert.deepEqual(normalizePlayerWindowSize('invalid'), { width: 1280, height: 800 })
})

test('cloud watcher notifies each terminal task once and isolates preferences', async () => {
  const notifications = []
  let calls = 0
  const watcher = new CloudTaskWatcher({
    intervalMs: 1000,
    listTasks: async () => { calls++; return [{ id: 'a', state: 'complete', name: 'A' }, { id: 'b', state: 'failed', name: 'B' }] },
    readPreferences: () => ({ notifyCloudComplete: true, notifyCloudFail: false }),
    notify: (item) => notifications.push(item),
  })
  watcher.start('acct-a', 2)
  await new Promise(resolve => setTimeout(resolve, 10))
  watcher.stop()
  assert.equal(calls, 1)
  assert.deepEqual(notifications.map(item => item.id), ['a'])
  assert.equal(notifications[0].accountScope, 'acct-a')
})

test('cloud watcher persists terminal dedupe and drops an in-flight stale response', async () => {
  const seenFile = path.join(fs.mkdtempSync(path.join(require('node:os').tmpdir(), 'phase09-seen-')), 'seen.json')
  let release
  const pending = new Promise(resolve => { release = resolve })
  const notifications = []
  const first = new CloudTaskWatcher({ seenFile, listTasks: async () => pending, notify: item => notifications.push(item), readPreferences: () => ({ notifyCloudComplete: true }) })
  first.start('a', 1)
  first.stop()
  release([{ id: 'x', state: 'complete' }])
  await new Promise(resolve => setTimeout(resolve, 5))
  assert.equal(notifications.length, 0)
  const second = new CloudTaskWatcher({ seenFile, listTasks: async () => [{ id: 'x', state: 'complete' }], notify: item => notifications.push(item), readPreferences: () => ({ notifyCloudComplete: true }), intervalMs: 1000 })
  second.start('a', 1)
  await new Promise(resolve => setTimeout(resolve, 5))
  second.stop()
  assert.equal(notifications.length, 1)
  const third = new CloudTaskWatcher({ seenFile, listTasks: async () => [{ id: 'x', state: 'complete' }], notify: item => notifications.push(item), readPreferences: () => ({ notifyCloudComplete: true }), intervalMs: 1000 })
  third.start('a', 1)
  await new Promise(resolve => setTimeout(resolve, 5))
  third.stop()
  assert.equal(notifications.length, 1)
})

test('cloud watcher idles with no active tasks and can be woken by a new task', async () => {
  let calls = 0
  const watcher = new CloudTaskWatcher({ intervalMs: 1000, listTasks: async () => { calls++; return [{ id: 'done', state: 'complete' }] }, readPreferences: () => ({ notifyCloudComplete: true }) })
  watcher.start('a', 1)
  await new Promise(resolve => setTimeout(resolve, 5))
  assert.equal(watcher._running, false)
  watcher.wake()
  await new Promise(resolve => setTimeout(resolve, 5))
  watcher.stop()
  assert.equal(calls, 2)
})

test('clipboard detector reads only when enabled and emits one magnet', () => {
  let reads = 0; let emitted = 0
  const detector = createClipboardMagnetDetector({ clipboard: { readText: () => { reads++; return 'magnet:?xt=urn:btih:ABC' } }, onMagnet: () => { emitted++ } })
  detector.inspect(); assert.equal(reads, 0)
  detector.setEnabled(true); detector.inspect(); detector.inspect()
  assert.equal(reads, 2); assert.equal(emitted, 1)
  detector.setEnabled(false); detector.inspect(); assert.equal(reads, 2)
})

test('power policy tracks transfer IDs idempotently and releases blocker', () => {
  const calls = []; const policy = createTransferPowerPolicy({ powerSaveBlocker: { start: () => { calls.push('start'); return 7 }, stop: id => calls.push(`stop:${id}`) } })
  policy.setEnabled(true); policy.observe({ id: 'a', state: 'running' }); policy.observe({ id: 'a', state: 'running' }); policy.observe({ id: 'a', state: 'finished' })
  assert.deepEqual(calls, ['start', 'stop:7'])
})

test('phase09 wiring declares torrent association and settings routes', () => {
  const builder = fs.readFileSync(path.join(__dirname, '..', 'electron-builder.yml'), 'utf8')
  const settings = fs.readFileSync(path.join(__dirname, '..', 'renderer', 'settings.html'), 'utf8')
  assert.match(builder, /fileAssociations:[\s\S]*ext: torrent/)
  for (const key of ['clipboardMagnetDetect', 'preventSleepDuringTransfer', 'separateAppFolders', 'btSubfolderFilter']) assert.match(settings, new RegExp(`data-setting="${key}"`))
  const ipc = fs.readFileSync(path.join(__dirname, '..', 'main', 'ipc.js'), 'utf8')
  const bridge = fs.readFileSync(path.join(__dirname, '..', 'renderer', 'bridge.js'), 'utf8')
  assert.match(ipc, /normalizePlayerWindowSize\(preference\)/)
  assert.match(bridge, /consumeIncomingIntents\(\)/)
  assert.match(ipc, /const boundedSize = mediaViewerResizeBounds\(preferredSize/)
  assert.match(settings, /torrentAssociationStatus[\s\S]*magnetHandlerStatus/)
  const services = fs.readFileSync(path.join(__dirname, '..', 'services', 'index.js'), 'utf8')
  assert.match(services, /sourceFolderName\(source\)[\s\S]*cloudWatcher\.wake\(\)/)
})
