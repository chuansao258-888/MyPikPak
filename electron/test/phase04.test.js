'use strict'

const assert = require('node:assert/strict')
const fs = require('node:fs')
const os = require('node:os')
const path = require('node:path')
const test = require('node:test')
const { SettingsStore } = require('../services/persistence/settings-store')
const { TransferManager } = require('../services/transfers/transfer-manager')
const { buildServices, disposeServiceRegistry } = require('../services')

function tempFile() {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'pikpak-phase04-'))
  return { dir, file: path.join(dir, 'done.bin') }
}

function servicesFor({ client, manager, settings }) {
  settings.deviceId = settings.deviceId || (() => 'test-device')
  const indexer = {
    sessionChanged() {}, status() { return {} },
    markStale() {}, clearCurrentAccount() {},
  }
  const registry = buildServices({
    client,
    transferManager: manager,
    settingsStore: settings,
    globalFileIndexer: indexer,
    tokenStore: { load() { return null } },
    fileIndex: { clear() {} },
    playbackHistoryObserver: { list() { return [] }, clear() {}, dispose() {} },
    playerService: { available() { return false }, dispose() {} },
    revealInFolder: async (value) => ({ seen: value }),
  })
  return registry
}

test('SettingsStore defaults askDownloadPath to true and persists opt-out', () => {
  const { dir } = tempFile()
  try {
    const file = path.join(dir, 'settings.json')
    const first = new SettingsStore(file)
    assert.equal(first.preferences().askDownloadPath, true)
    first.setPreference('askDownloadPath', false)
    assert.equal(new SettingsStore(file).preferences().askDownloadPath, false)
  } finally {
    fs.rmSync(dir, { recursive: true, force: true })
  }
})

test('folder download walks every page, preserves cloud paths, and keeps partial failures', async () => {
  const calls = []
  const pages = {
    root: { files: [
      { id: 'a', name: 'a.bin', kind: 'drive#file' },
      { id: 'sub', name: 'Nested', kind: 'drive#folder' },
    ], nextPageToken: 'p2' },
    p2: { files: [{ id: 'b', name: 'b.bin', kind: 'drive#file' }], nextPageToken: '' },
    sub: { files: [{ id: 'bad', name: 'bad.bin', kind: 'drive#file' }], nextPageToken: '' },
  }
  const client = {
    async listFiles(parent, token) {
      calls.push([parent, token])
      if (parent === 'sub') throw new Error('subtree unavailable')
      return parent === 'root' && token === 'p2' ? pages.p2 : pages[parent]
    },
    async resolveFileUrl(id) {
      if (id === 'b') throw new Error('expired')
      return `https://cdn.example/${id}`
    },
  }
  const queued = []
  const manager = {
    downloadUrl(id, name, url, relativePath) {
      queued.push({ id, name, url, relativePath })
      return id === 'a' ? 'transfer-a' : ''
    },
    listSnapshots() { return [] },
  }
  const settings = { preferences() { return { askDownloadPath: false } }, downloadPath() { return '' } }
  const services = servicesFor({ client, manager, settings })
  try {
    const result = await services.transfers.downloadFolder('root', 'Folder')
    assert.equal(result.ok, true)
    assert.deepEqual(result.value.failedPaths, ['Folder/b.bin', 'Folder/Nested'])
    assert.equal(result.value.failedCount, 2)
    assert.equal(result.value.queued, 1)
    assert.deepEqual(queued[0], {
      id: 'a', name: 'a.bin', url: 'https://cdn.example/a', relativePath: 'Folder/a.bin',
    })
    assert.deepEqual(calls, [['root', ''], ['root', 'p2'], ['sub', '']])
  } finally {
    await disposeServiceRegistry(services)
  }
})

test('nested TransferManager destinations remain inside the download directory and dedupe siblings', () => {
  const { dir } = tempFile()
  try {
    const manager = new TransferManager({ downloadDirectory: dir, dataTransport: async () => ({}) })
    const first = manager.downloadUrl('a', 'same.bin', 'https://cdn/a', 'Folder/same.bin')
    const second = manager.downloadUrl('b', 'same.bin', 'https://cdn/b', 'Folder/same.bin')
    const sentinel = manager.downloadUrl('c', 'sentinel.bin', 'https://cdn/c', '../../outside.bin')
    assert.ok(first && second && sentinel)
    const paths = manager.entries.map((entry) => entry.destPath)
    assert.equal(paths.length, 3)
    assert.ok(paths.every((value) => path.relative(dir, value) && !path.relative(dir, value).startsWith('..')))
    assert.notEqual(paths[0], paths[1])
    assert.match(paths[1], /Folder[\\/]same \(1\)\.bin$/)
    assert.ok(!path.relative(dir, paths[2]).startsWith('..'))
  } finally {
    fs.rmSync(dir, { recursive: true, force: true })
  }
})

test('revealInFolder accepts only a finished id and returns no local path', async () => {
  const { dir, file } = tempFile()
  fs.writeFileSync(file, 'ok')
  let shown = ''
  const manager = {
    localPathForReveal(id) {
      if (id !== 'done') throw new Error('completed download not found')
      return file
    },
    listSnapshots() { return [] },
  }
  const client = {}
  const settings = { deviceId() { return 'test-device' }, preferences() { return {} }, downloadPath() { return dir } }
  const services = buildServices({
    client, transferManager: manager, settingsStore: settings,
    globalFileIndexer: { sessionChanged() {}, status() { return {} } },
    tokenStore: { load() { return null } }, fileIndex: { clear() {} },
    playbackHistoryObserver: { list() { return [] }, clear() {}, dispose() {} },
    playerService: { available() { return false }, dispose() {} },
    revealInFolder: async (value) => { shown = value },
  })
  try {
    const ok = await services.transfers.revealInFolder('done')
    assert.deepEqual(ok.value, { revealed: true })
    assert.equal(shown, file)
    assert.equal(JSON.stringify(ok).includes(file), false)
    const missing = await services.transfers.revealInFolder('missing')
    assert.equal(missing.ok, false)
    assert.equal(missing.reason, 'completed download not found')
  } finally {
    await disposeServiceRegistry(services)
    fs.rmSync(dir, { recursive: true, force: true })
  }
})

test('renderer wiring keeps path ownership in Main and exposes the download dialog', () => {
  const bridge = fs.readFileSync(path.join(__dirname, '../renderer/bridge.js'), 'utf8')
  const index = fs.readFileSync(path.join(__dirname, '../renderer/index.html'), 'utf8')
  const settings = fs.readFileSync(path.join(__dirname, '../renderer/settings.html'), 'utf8')
  assert.match(bridge, /invoke\('transfers', 'downloadFolder', file\.id, file\.name\)/)
  assert.match(bridge, /setMode\('downloads'\)[\s\S]{0,180}invoke\('transfers', 'downloadFolder'/)
  assert.match(bridge, /invoke\('transfers', 'revealInFolder', id\)/)
  assert.doesNotMatch(bridge, /revealInFolder[^\n]*destPath/)
  assert.match(index, /id="dlg-download-confirm"/)
  assert.match(settings, /data-setting="askDownloadPath"/)
})

test('single-file renderer route cannot supply a competing relative destination', async () => {
  const calls = []
  const manager = {
    downloadUrl(...args) { calls.push(args); return 'transfer-1' },
    listSnapshots() { return [] },
  }
  const settings = { deviceId() { return 'test-device' }, preferences() { return {} }, downloadPath() { return '' } }
  const services = servicesFor({ client: {}, manager, settings })
  try {
    const result = await services.transfers.downloadUrl('file', 'name.bin', 'https://cdn/name', '../../escape')
    assert.equal(result.ok, true)
    assert.deepEqual(calls, [['file', 'name.bin', 'https://cdn/name']])
  } finally {
    await disposeServiceRegistry(services)
  }
})

test('folder pagination distinguishes the 100-item page boundary from item 101', async () => {
  const first = Array.from({ length: 100 }, (_, index) => ({
    id: `f${index}`, name: `f${index}.bin`, kind: 'drive#file',
  }))
  const second = [{ id: 'f100', name: 'f100.bin', kind: 'drive#file' }]
  const client = {
    async listFiles(parent, token) {
      assert.equal(parent, 'root')
      return token ? { files: second, nextPageToken: '' } : { files: first, nextPageToken: 'page-2' }
    },
    async resolveFileUrl(id) { return `https://cdn/${id}` },
  }
  const paths = []
  const manager = {
    downloadUrl(id, name, url, relativePath) { paths.push(relativePath); return id },
    listSnapshots() { return [] },
  }
  const settings = { deviceId() { return 'test-device' }, preferences() { return {} }, downloadPath() { return '' } }
  const services = servicesFor({ client, manager, settings })
  try {
    const result = await services.transfers.downloadFolder('root', 'Folder')
    assert.equal(result.ok, true)
    assert.equal(result.value.queued, 101)
    assert.equal(result.value.failedCount, 0)
    assert.equal(paths.at(-1), 'Folder/f100.bin')
  } finally {
    await disposeServiceRegistry(services)
  }
})

test('folder expansion queues discovered entries before the complete walk resolves', async () => {
  let releaseSecond
  const secondReady = new Promise((resolve) => { releaseSecond = resolve })
  const queued = []
  const client = {
    async listFiles() {
      return {
        files: [
          { id: 'first', name: 'first.bin', kind: 'drive#file' },
          { id: 'second', name: 'second.bin', kind: 'drive#file' },
        ],
        nextPageToken: '',
      }
    },
    async resolveFileUrl(id) {
      if (id === 'second') await secondReady
      return `https://cdn/${id}`
    },
  }
  const manager = {
    downloadUrl(id, name, url, relativePath) {
      queued.push({ id, relativePath })
      return `transfer-${id}`
    },
    listSnapshots() { return [] },
  }
  const settings = { deviceId() { return 'test-device' }, preferences() { return {} }, downloadPath() { return '' } }
  const services = servicesFor({ client, manager, settings })
  try {
    const walk = services.transfers.downloadFolder('root', 'Folder')
    await new Promise((resolve) => setImmediate(resolve))
    assert.deepEqual(queued, [{ id: 'first', relativePath: 'Folder/first.bin' }])
    releaseSecond()
    const result = await walk
    assert.equal(result.ok, true)
    assert.equal(result.value.queued, 2)
    assert.deepEqual(queued.map((entry) => entry.id), ['first', 'second'])
  } finally {
    releaseSecond()
    await disposeServiceRegistry(services)
  }
})

test('busy transfer rendering keeps queued rows visible and only shows loading for an empty list', () => {
  const bridge = fs.readFileSync(path.join(__dirname, '../renderer/bridge.js'), 'utf8')
  const condition = /if \((state\.busy && state\.mode === 'downloads' && !transfers\.length)\)/.exec(bridge)
  assert.ok(condition, 'busy transfer empty-state guard is missing')
  const showsLoading = new Function('state', 'transfers', `return ${condition[1]}`)
  assert.equal(showsLoading({ busy: true, mode: 'downloads' }, []), true)
  assert.equal(showsLoading({ busy: true, mode: 'downloads' }, [{ id: 'queued' }]), false)
  assert.equal(showsLoading({ busy: false, mode: 'downloads' }, []), false)
})
