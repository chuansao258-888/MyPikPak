const test = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const os = require('node:os')
const path = require('node:path')
const { EventEmitter } = require('node:events')
const { SettingsStore } = require('../services/persistence/settings-store')
const { FileIndexDb } = require('../services/persistence/file-index-db')
const { checkUpdate, UPDATE_RELEASE_URL, buildServices, disposeServiceRegistry } = require('../services')
const { MemoryTokenStore } = require('../services/persistence/memory-token-store')

function tempDir(prefix = 'pikpak-phase07-') {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix))
}

function fakeSettings(preferences = {}) {
  return {
    deviceId: () => 'wdi10.phase07-test-device',
    downloadPath: () => '',
    preferences: () => ({ ...preferences }),
    setPreference: (key, value) => ({ ...preferences, [key]: value }),
    setPreferences: (patch) => ({ ...preferences, ...patch }),
  }
}

test('settings canonical migration removes invented keys and preserves legacy false', () => {
  const dir = tempDir()
  const file = path.join(dir, 'settings.json')
  fs.writeFileSync(file, JSON.stringify({
    deviceId: 'wdi10.legacy',
    unknownRoot: 'remove-me',
    preferences: {
      downloadCompleteNotification: false,
      autoSync: true,
      syncWifiOnly: true,
      hideSharedFilenames: true,
      encryptOfflineTasks: true,
      unknownPreference: 'remove-me',
    },
  }))
  try {
    const store = new SettingsStore(file)
    assert.equal(store.preferences().notifyDownloadComplete, false)
    store.setPreference('notifyDownloadFail', false)
    const saved = JSON.parse(fs.readFileSync(file, 'utf8'))
    assert.deepEqual(Object.keys(saved).sort(), ['deviceId', 'preferences'])
    assert.equal(saved.preferences.notifyDownloadComplete, false)
    for (const key of ['autoSync', 'syncWifiOnly', 'hideSharedFilenames', 'encryptOfflineTasks', 'downloadCompleteNotification', 'unknownPreference']) {
      assert.equal(Object.prototype.hasOwnProperty.call(saved.preferences, key), false, key)
    }
  } finally {
    fs.rmSync(dir, { recursive: true, force: true })
  }
})

test('new notification key wins over the legacy key during migration', () => {
  const dir = tempDir()
  const file = path.join(dir, 'settings.json')
  try {
    fs.writeFileSync(file, JSON.stringify({ preferences: { notifyDownloadComplete: true, downloadCompleteNotification: false } }))
    assert.equal(new SettingsStore(file).preferences().notifyDownloadComplete, true)
    new SettingsStore(file).setPreference('theme', 'dark')
    const saved = JSON.parse(fs.readFileSync(file, 'utf8'))
    assert.equal(saved.preferences.notifyDownloadComplete, true)
    assert.equal(Object.prototype.hasOwnProperty.call(saved.preferences, 'downloadCompleteNotification'), false)
  } finally {
    fs.rmSync(dir, { recursive: true, force: true })
  }
})

test('settings migration is idempotent and startupPage has a seven-value domain', () => {
  const dir = tempDir()
  const file = path.join(dir, 'settings.json')
  try {
    const store = new SettingsStore(file)
    store.setPreferences({ startupPage: 'not-a-page', notifyDownloadComplete: false })
    const first = fs.readFileSync(file)
    store.setPreference('theme', 'light')
    const second = fs.readFileSync(file)
    assert.equal(new SettingsStore(file).preferences().startupPage, 'files')
    assert.notDeepEqual(first, second)
    store.setPreference('theme', 'light')
    assert.deepEqual(second, fs.readFileSync(file))
  } finally {
    fs.rmSync(dir, { recursive: true, force: true })
  }
})

test('corrupt settings fall back to defaults and next save is canonical JSON', () => {
  const dir = tempDir()
  const file = path.join(dir, 'settings.json')
  try {
    fs.writeFileSync(file, '{broken')
    const store = new SettingsStore(file)
    assert.equal(store.preferences().startupPage, 'files')
    store.setPreference('theme', 'light')
    assert.equal(JSON.parse(fs.readFileSync(file, 'utf8')).preferences.theme, 'light')
  } finally {
    fs.rmSync(dir, { recursive: true, force: true })
  }
})

test('SQLite cache stats count only owned index and sidecars', () => {
  const dir = tempDir()
  const dbPath = path.join(dir, 'fileindex.db')
  const db = new FileIndexDb(dbPath)
  try {
    db.upsert('', [{ id: 'f1', name: 'one', kind: 'file' }])
    fs.writeFileSync(`${dbPath}-wal`, Buffer.alloc(7))
    fs.writeFileSync(`${dbPath}-shm`, Buffer.alloc(11))
    const stats = db.cacheStats()
    assert.equal(stats.thumbnailBytes, 0)
    assert.equal(stats.totalBytes, stats.indexBytes)
    assert.equal(stats.indexBytes, fs.statSync(dbPath).size + 18)
  } finally {
    db.close()
    fs.rmSync(dir, { recursive: true, force: true })
  }
})

test('SQLite clear leaves an empty usable index and reports real size', () => {
  const dir = tempDir()
  const db = new FileIndexDb(path.join(dir, 'fileindex.db'))
  try {
    db.upsert('', [{ id: 'f1', name: 'one', kind: 'file' }])
    assert.equal(db.children('').length, 1)
    assert.equal(db.clear(), true)
    assert.deepEqual(db.children(''), [])
    assert.equal(db.cacheStats().thumbnailBytes, 0)
  } finally {
    db.close()
    fs.rmSync(dir, { recursive: true, force: true })
  }
})

test('SQLite clear rebuilds the owned database when VACUUM throws', () => {
  const dir = tempDir()
  const db = new FileIndexDb(path.join(dir, 'fileindex.db'))
  try {
    db.upsert('', [{ id: 'f1', name: 'one', kind: 'file' }])
    const originalHandle = db._db
    db._db.exec = () => { throw new Error('vacuum failed') }
    assert.equal(db.clear(), true)
    assert.notEqual(db._db, originalHandle)
    assert.deepEqual(db.children(''), [])
    assert.equal(fs.existsSync(path.join(dir, 'fileindex.db')), true)
  } finally {
    db.close()
    fs.rmSync(dir, { recursive: true, force: true })
  }
})

test('update check uses one fixed GitHub release URL and parses version safely', async () => {
  const calls = []
  const result = await checkUpdate(async (url, options) => {
    calls.push([url, options])
    return { ok: true, json: async () => ({ tag_name: 'v9.9.9', html_url: 'https://github.com/chuansao258-888/MyPikPak/releases/tag/v9.9.9' }) }
  })
  assert.equal(calls.length, 1)
  assert.equal(calls[0][0], UPDATE_RELEASE_URL)
  assert.equal(calls[0][1].headers.Authorization, undefined)
  assert.equal(result.releaseUrl.includes('/releases/'), true)
  assert.equal(result.upToDate, false)
})

test('update check classifies network, rate limit, server, and malformed responses as failures', async () => {
  await assert.rejects(() => checkUpdate(async () => { throw new Error('offline') }), (error) => error.code === 'update_network')
  await assert.rejects(() => checkUpdate(async () => ({ ok: false, status: 429 })), (error) => error.code === 'update_rate_limited')
  await assert.rejects(() => checkUpdate(async () => ({ ok: false, status: 503 })), (error) => error.code === 'update_http_503')
  await assert.rejects(() => checkUpdate(async () => ({ ok: true, json: async () => ({}) })), (error) => error.code === 'update_response_malformed')
})

test('update check aborts and classifies a request that never settles', async () => {
  const originalSetTimeout = global.setTimeout
  const originalClearTimeout = global.clearTimeout
  global.setTimeout = (callback) => { callback(); return 0 }
  global.clearTimeout = () => {}
  try {
    await assert.rejects(() => checkUpdate(() => new Promise(() => {})), (error) => error.code === 'update_timeout')
  } finally {
    global.setTimeout = originalSetTimeout
    global.clearTimeout = originalClearTimeout
  }
})

test('transfer notifications are independently gated and redact paths/errors', async () => {
  const manager = new EventEmitter()
  const messages = []
  const snapshots = new Map([
    ['d1', { id: 'd1', name: 'C:\\secret\\movie.mp4', direction: 'down', state: 'finished' }],
    ['u1', { id: 'u1', name: '/private/upload.zip', direction: 'up', state: 'finished' }],
  ])
  manager.snapshot = (id) => snapshots.get(id)
  manager.listSnapshots = () => []
  manager.downloadUrl = () => ''
  manager.uploadFile = () => ''
  manager.pause = () => {}
  manager.resume = () => {}
  manager.cancel = () => {}
  manager.setDownloadDirectory = () => {}
  manager.setDownloadConcurrency = () => 3
  manager.initialize = () => Promise.resolve()
  manager.dispose = () => {}
  const services = buildServices({
    tokenStore: new MemoryTokenStore(),
    settingsStore: fakeSettings({ notifyDownloadComplete: true, notifyDownloadFail: false, notifyUploadComplete: false, notifyUploadFail: true }),
    transferManager: manager,
    fileIndex: { upsert() {}, clear() {}, cacheStats: () => ({ indexBytes: 0, thumbnailBytes: 0, totalBytes: 0 }) },
    onNotification: (message) => messages.push(message),
  })
  manager.emit('transferFinished', { id: 'd1', direction: 'down' })
  manager.emit('transferFinished', { id: 'u1', direction: 'up' })
  manager.emit('entryChanged', null, { id: 'u1', name: '/private/upload.zip', direction: 'up', state: 'failed', error: 'token=secret' })
  assert.equal(messages.length, 2)
  assert.match(messages[0].body, /movie\.mp4/)
  assert.doesNotMatch(messages[0].body, /secret|\\/)
  assert.match(messages[1].body, /upload\.zip/)
  assert.doesNotMatch(JSON.stringify(messages), /token=|private|C:/)
  assert.equal(manager.listenerCount('entryChanged'), 1)
  await disposeServiceRegistry(services)
  assert.equal(manager.listenerCount('entryChanged'), 0)
  assert.equal(manager.listenerCount('entriesReset'), 0)
  assert.equal(manager.listenerCount('transferFinished'), 0)
})

test('settings and main wiring keep tray, update, and six notification surfaces present', () => {
  const settings = fs.readFileSync(path.join(__dirname, '..', 'renderer', 'settings.html'), 'utf8')
  const main = fs.readFileSync(path.join(__dirname, '..', 'main', 'index.js'), 'utf8')
  assert.match(settings, /checkUpdateBtn/)
  assert.match(settings, /checked\('settings','checkUpdate'\)/)
  for (const key of ['notifyDownloadComplete', 'notifyDownloadFail', 'notifyUploadComplete', 'notifyUploadFail', 'notifyCloudComplete', 'notifyCloudFail']) {
    assert.match(settings, new RegExp(`data-setting="${key}"`))
  }
  assert.doesNotMatch(settings, /data-setting="(?:autoSync|syncWifiOnly|hideSharedFilenames|encryptOfflineTasks)"/)
  assert.match(main, /new Tray\(/)
  assert.match(main, /minimizeToTrayEnabled\(\)/)
  assert.match(main, /event\.preventDefault\(\)\s*\n\s*win\.hide\(\)/)
  assert.match(main, /showDesktopNotification/)
})

test('phase07 plan count is exact and hardware acceleration persists after restart', () => {
  const plan = fs.readFileSync(path.join(__dirname, '..', '..', 'docs', 'plans', 'official-parity-phase07.md'), 'utf8')
  const ids = [...plan.matchAll(/^\| (AC-0(?:6[0-9]|7[0-5])) \|/gm)].map((match) => match[1])
  assert.equal(ids.length, 16)
  assert.equal(new Set(ids).size, 16)
  assert.match(plan, /共 16 条 AC，16 个唯一 ID，Primary AUTO 16 \/ MANUAL 0/)
  assert.match(plan, /DoD：\*\*16 条 AC\*\*/)
  const viewer = fs.readFileSync(path.join(__dirname, '..', 'renderer', 'media-viewer.js'), 'utf8')
  assert.ok(viewer.indexOf("restartCurrentVideo({ hardwareAcceleration: next }, context)") < viewer.indexOf("invoke('settings', 'set', 'hardwareAcceleration', next)"))
  assert.match(viewer, /if \(restarted\)[\s\S]*restartCurrentVideo\(\{ hardwareAcceleration: previous \}, context\)/)
})
