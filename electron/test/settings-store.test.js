const test = require('node:test')
const assert = require('node:assert')
const fs = require('node:fs')
const os = require('node:os')
const path = require('node:path')
const { SettingsStore } = require('../services/persistence/settings-store')

function tempFile(name) {
  return path.join(fs.mkdtempSync(path.join(os.tmpdir(), 'pikpak-settings-')), name)
}

test('SettingsStore generates a stable wdi10 device id', () => {
  const file = tempFile('settings.json')
  const first = new SettingsStore(file).deviceId()
  assert.match(first, /^wdi10\.[0-9a-f]{32}$/)
  assert.strictEqual(new SettingsStore(file).deviceId(), first)
})

test('SettingsStore can persist a migrated device id', () => {
  const file = tempFile('settings.json')
  const store = new SettingsStore(file)
  store.setDeviceId('wdi10.migrated-device-id')
  assert.strictEqual(new SettingsStore(file).deviceId(), 'wdi10.migrated-device-id')
})

test('SettingsStore persists the download path', () => {
  const file = tempFile('settings.json')
  const store = new SettingsStore(file)
  store.setDownloadPath('D:\\Downloads')
  assert.strictEqual(new SettingsStore(file).downloadPath(), 'D:\\Downloads')
})

test('SettingsStore persists typed preferences', () => {
  const file = tempFile('settings.json')
  const store = new SettingsStore(file)

  const first = store.setPreferences({
    theme: 'light',
    downloadConcurrency: '5',
    notifyDownloadFail: false,
  })

  assert.strictEqual(first.theme, 'light')
  assert.strictEqual(first.downloadConcurrency, 5)
  assert.strictEqual(first.notifyDownloadFail, false)

  const loaded = new SettingsStore(file).preferences()
  assert.strictEqual(loaded.theme, 'light')
  assert.strictEqual(loaded.downloadConcurrency, 5)
  assert.strictEqual(loaded.notifyDownloadFail, false)
  assert.strictEqual(Object.prototype.hasOwnProperty.call(loaded, 'autoSync'), false)
  assert.strictEqual(loaded.minimizeToTray, true)
  assert.strictEqual(Object.prototype.hasOwnProperty.call(loaded, 'playHistoryClearedAt'), false)
})

test('SettingsStore rejects unknown preferences', () => {
  const file = tempFile('settings.json')
  const store = new SettingsStore(file)
  assert.throws(() => store.setPreference('surprise', true), /unknown setting/)
})

test('SettingsStore bounds theme preferences to the supported global modes', () => {
  const file = tempFile('settings.json')
  const store = new SettingsStore(file)

  assert.strictEqual(store.setPreference('theme', 'system').theme, 'system')
  assert.strictEqual(store.setPreference('theme', 'sepia').theme, 'dark')
  assert.strictEqual(new SettingsStore(file).preferences().theme, 'dark')
})

test('SettingsStore accepts only supported download concurrency values and falls back to three', () => {
  const file = tempFile('settings.json')
  const store = new SettingsStore(file)

  for (const value of [1, 2, 3, 5]) {
    assert.strictEqual(store.setPreference('downloadConcurrency', value).downloadConcurrency, value)
  }
  for (const value of [0, 4, 6, 'invalid', null]) {
    assert.strictEqual(store.setPreference('downloadConcurrency', value).downloadConcurrency, 3)
  }
})
