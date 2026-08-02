const assert = require('node:assert/strict')
const fs = require('node:fs')
const os = require('node:os')
const path = require('node:path')
const test = require('node:test')
const vm = require('node:vm')
const { UploadSelectionCoordinator } = require('../services/transfers/upload-selection-coordinator')
const { parseFileDetailResponse } = require('../services/api/pikpak-helpers')

const bridgeSource = fs.readFileSync(path.join(__dirname, '..', 'renderer', 'bridge.js'), 'utf8')

function loadOpenFileRouteHarness() {
  const start = bridgeSource.indexOf('  function openFile(file) {')
  const end = bridgeSource.indexOf('  async function showFileDetails', start)
  assert.ok(start >= 0 && end > start)
  const media = []
  const downloads = []
  const context = {
    module: { exports: {} }, Promise, Error, AbortController,
    state: { mode: 'files', parentId: '', decompressGeneration: 0, decompressController: null, decompressRequestId: '' },
    $: () => null, $$: () => [],
    isFolder: () => false,
    isImage: (file) => file.kind === 'image',
    isVideo: () => false,
    isArchive: () => false,
    openMediaWindow: (file) => media.push(file),
    queueDownload: (file) => downloads.push(file),
  }
  vm.runInNewContext(`${bridgeSource.slice(start, end)}\nmodule.exports = { openFile }`, context)
  return { ...context.module.exports, media, downloads }
}

test('drag upload executes preload path extraction and the Main IPC boundary', async () => {
  const preload = fs.readFileSync(path.join(__dirname, '..', 'preload', 'index.js'), 'utf8')
  const calls = []
  const exposed = {}
  const electron = {
    contextBridge: { exposeInMainWorld: (_name, api) => Object.assign(exposed, api) },
    ipcRenderer: {
      invoke: async (...args) => {
        calls.push(args)
        return args[0] === 'pikpak:prepare-dropped-upload' ? 'drop-token' : { ok: true, value: { queued: 1 } }
      },
      on: () => {}, removeListener: () => {},
    },
    webUtils: { getPathForFile: (file) => file.path || '' },
  }
  vm.runInNewContext(preload, { require: () => electron, module: { exports: {} } })
  const result = await exposed.queueDroppedUpload([{ path: 'C:\\Users\\secret.txt' }, { path: '' }], 'parent-1')
  assert.deepEqual(result, { ok: true, value: { queued: 1 } })
  assert.deepEqual(JSON.parse(JSON.stringify(calls)), [
    ['pikpak:prepare-dropped-upload', ['C:\\Users\\secret.txt']],
    ['pikpak:queue-dropped-upload', 'drop-token', 'parent-1'],
  ])
  assert.doesNotMatch(JSON.stringify(result), /C:\\Users\\secret/i)
})

test('phase10 keeps local paths out of renderer source and DTO contracts', () => {
  assert.doesNotMatch(bridgeSource, /destPath|sourcePath|stagingPath/)
})

test('non-media open route downloads while media uses the viewer', () => {
  const harness = loadOpenFileRouteHarness()
  harness.openFile({ id: 'media-1', name: 'photo.jpg', kind: 'image' })
  harness.openFile({ id: 'doc-1', name: 'notes.txt', kind: 'file' })
  assert.deepEqual(harness.media.map((file) => file.id), ['media-1'])
  assert.deepEqual(harness.downloads.map((file) => file.id), ['doc-1'])
})

test('upload name policy supports keep-both, skip, and cancel', () => {
  const { chooseRemoteName } = require('../services/transfers/upload-name-policy')
  assert.equal(chooseRemoteName('a.txt', ['a.txt'], 'keepBoth').remoteName, 'a (1).txt')
  assert.equal(chooseRemoteName('a.txt', ['a.txt'], 'skip').action, 'skip')
  assert.throws(() => chooseRemoteName('a.txt', ['a.txt'], 'cancel'), /conflict/)
})

test('file detail parser executes the provider whitelist and strips unknown fields', () => {
  const raw = JSON.stringify({ data: {
    id: 'file-1', name: 'report.txt', kind: 'drive#file', parent_id: 'folder-1', parent_name: 'Docs',
    source: 'Upload', mime_type: 'text/plain', size: '12', created_time: '10', modified_time: '11',
    secret: 'must-not-cross', localPath: 'C:\\Users\\secret.txt',
  } })
  const result = parseFileDetailResponse(raw)
  assert.equal(result.ok, true)
  assert.deepEqual(Object.keys(result.value).sort(), [
    'createdTime', 'id', 'kind', 'mimeType', 'modifiedTime', 'name', 'parentId', 'parentName', 'size', 'source',
  ])
  assert.doesNotMatch(JSON.stringify(result), /must-not-cross|C:\\\\Users/i)
})

test('upload coordinator rejects destroyed sender and auth changes before mutation', async (t) => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'phase10-upload-'))
  t.after(() => fs.rmSync(root, { recursive: true, force: true }))
  const file = path.join(root, 'file.txt')
  fs.writeFileSync(file, 'x')
  const auth = {
    authEpoch: 1,
    hasValidAccessToken: () => true,
    isRefreshExpired: () => false,
  }
  const sender = { isDestroyed: () => true }
  let uploads = 0
  const selection = new UploadSelectionCoordinator({
    auth,
    fs: fs.promises,
    path,
    transferManager: { uploadFile: () => { uploads += 1; return 'never' } },
  })
  const destroyed = await selection.queuePaths([file], '', { sender })
  assert.equal(destroyed.code, 'upload_sender_destroyed')
  assert.equal(uploads, 0)
  assert.doesNotMatch(JSON.stringify(destroyed), /phase10-upload|file\.txt/i)

  const changingFs = {
    ...fs.promises,
    lstat: async (...args) => {
      auth.authEpoch = 2
      return fs.promises.lstat(...args)
    },
  }
  const liveSender = { isDestroyed: () => false }
  const changed = await new UploadSelectionCoordinator({
    auth,
    fs: changingFs,
    path,
    transferManager: { uploadFile: () => { uploads += 1; return 'never' } },
  }).queuePaths([file], '', { sender: liveSender })
  assert.equal(changed.code, 'auth_session_changed')
  assert.equal(uploads, 0)
  assert.doesNotMatch(JSON.stringify(changed), /phase10-upload|file\.txt/i)
})
