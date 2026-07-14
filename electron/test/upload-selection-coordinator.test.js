const test = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const os = require('node:os')
const path = require('node:path')
const { UploadSelectionCoordinator } = require('../services/transfers/upload-selection-coordinator')

function fixture(t) {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'pikpak-upload-selection-'))
  t.after(() => fs.rmSync(root, { recursive: true, force: true }))
  return root
}

function sender() {
  return { destroyed: false, isDestroyed() { return this.destroyed } }
}

function auth(epoch = 7) {
  return {
    authEpoch: epoch,
    tokens: { refresh: 'test-only' },
    hasValidAccessToken: () => true,
    isRefreshExpired: () => false,
  }
}

function coordinator(options = {}) {
  return new UploadSelectionCoordinator({
    dialog: options.dialog,
    fs: options.fs || fs.promises,
    path: options.path || path,
    auth: options.auth || auth(),
    client: options.client || { createFolder: async () => { throw new Error('unexpected mkdir') } },
    transferManager: options.transferManager || { uploadFile: () => { throw new Error('unexpected upload') } },
    markSearchStale: options.markSearchStale || (() => {}),
    limits: options.limits,
  })
}

function assertPathFree(result, root) {
  const serialized = JSON.stringify(result)
  assert.doesNotMatch(serialized, new RegExp(root.replace(/[.*+?^${}()|[\]\\]/g, '\\$&'), 'i'))
  assert.doesNotMatch(serialized, /file:\/\//i)
  assert.doesNotMatch(serialized, /https?:\/\//i)
}

test('multi-file selection uses one multiSelections dialog, de-dupes and queues valid files in order', async (t) => {
  const root = fixture(t)
  const first = path.join(root, 'A.txt')
  const second = path.join(root, 'b.txt')
  const directory = path.join(root, 'not-a-file')
  fs.writeFileSync(first, 'a')
  fs.writeFileSync(second, 'b')
  fs.mkdirSync(directory)
  const picker = []
  const queued = []
  const selection = coordinator({
    dialog: { showOpenDialog: async (_parent, config) => {
      picker.push(config)
      return { canceled: false, filePaths: [first, first.toUpperCase(), directory, second, path.join(root, 'missing')] }
    } },
    transferManager: { uploadFile: (filePath, parentId, options) => {
      queued.push([filePath, parentId, options.expectedAuthEpoch])
      return `id-${queued.length}`
    } },
  })

  const result = await selection.queue('files', ' cloud-parent ', { sender: sender(), parentWindow: {} })

  assert.deepStrictEqual(picker[0].properties, ['openFile', 'multiSelections'])
  assert.deepStrictEqual(queued, [[first, 'cloud-parent', 7], [second, 'cloud-parent', 7]])
  assert.deepStrictEqual(result, {
    ok: true,
    value: {
      kind: 'files', canceled: false, selected: 5,
      discoveredFiles: 2, discoveredFolders: 0, createdFolders: 0, queuedFiles: 2,
      skippedEntries: 3, failedFiles: 0, failedFolders: 0,
      unattemptedFiles: 0, unattemptedFolders: 0, stopped: false, partial: true,
    },
  })
  assertPathFree(result, root)
})

test('cancel is path-free and performs no mutation or queue work', async () => {
  let uploads = 0
  let mkdirs = 0
  const selection = coordinator({
    dialog: { showOpenDialog: async () => ({ canceled: true, filePaths: [] }) },
    client: { createFolder: async () => { mkdirs += 1 } },
    transferManager: { uploadFile: () => { uploads += 1 } },
  })

  const result = await selection.queue('folder', '', { sender: sender() })

  assert.strictEqual(result.ok, true)
  assert.strictEqual(result.value.canceled, true)
  assert.strictEqual(result.value.selected, 0)
  assert.strictEqual(uploads, 0)
  assert.strictEqual(mkdirs, 0)
})

test('folder upload creates root, nested and empty directories top-down before queueing files', async (t) => {
  const root = fixture(t)
  const nested = path.join(root, 'alpha', 'nested')
  const empty = path.join(root, 'empty')
  fs.mkdirSync(nested, { recursive: true })
  fs.mkdirSync(empty)
  fs.writeFileSync(path.join(root, 'z.txt'), 'z')
  fs.writeFileSync(path.join(nested, 'a.txt'), 'a')
  const mkdirs = []
  const queued = []
  const ids = new Map()
  const selection = coordinator({
    dialog: { showOpenDialog: async (config) => {
      assert.deepStrictEqual(config.properties, ['openDirectory'])
      return { canceled: false, filePaths: [root] }
    } },
    client: { createFolder: async (name, parentId, options) => {
      const id = `folder-${mkdirs.length + 1}`
      mkdirs.push([name, parentId, options.expectedAuthEpoch])
      ids.set(name, id)
      return { operation: 'mkdir', id, parentId }
    } },
    transferManager: { uploadFile: (filePath, parentId, options) => {
      queued.push([path.relative(root, filePath), parentId, options.expectedAuthEpoch])
      return `upload-${queued.length}`
    } },
  })

  const result = await selection.queue('folder', 'destination', { sender: sender() })

  assert.deepStrictEqual(mkdirs, [
    [path.basename(root), 'destination', 7],
    ['alpha', 'folder-1', 7],
    ['nested', 'folder-2', 7],
    ['empty', 'folder-1', 7],
  ])
  assert.deepStrictEqual(queued, [
    [path.join('alpha', 'nested', 'a.txt'), 'folder-3', 7],
    ['z.txt', 'folder-1', 7],
  ])
  assert.strictEqual(result.ok, true)
  assert.deepStrictEqual(result.value, {
    kind: 'folder', canceled: false, selected: 1,
    discoveredFiles: 2, discoveredFolders: 4, createdFolders: 4, queuedFiles: 2,
    skippedEntries: 0, failedFiles: 0, failedFolders: 0,
    unattemptedFiles: 0, unattemptedFolders: 0, stopped: false, partial: false,
  })
  assertPathFree(result, root)
})

test('folder discovery skips unsupported entries and rejects limits before cloud mutation', async (t) => {
  const root = fixture(t)
  fs.writeFileSync(path.join(root, 'one.txt'), '1')
  fs.writeFileSync(path.join(root, 'two.txt'), '2')
  let mutations = 0
  const selection = coordinator({
    dialog: { showOpenDialog: async () => ({ canceled: false, filePaths: [root] }) },
    client: { createFolder: async () => { mutations += 1 } },
    transferManager: { uploadFile: () => { mutations += 1 } },
    limits: { maxFiles: 1, maxNodes: 20, maxDepth: 64 },
  })

  const result = await selection.queue('folder', '', { sender: sender() })

  assert.strictEqual(result.ok, false)
  assert.strictEqual(result.code, 'upload_discovery_limit')
  assert.strictEqual(mutations, 0)
  assert.strictEqual(result.summary.discoveredFiles, 0)
  assertPathFree(result, root)
})

test('an unreadable root fails before mutation without exposing the selected path', async (t) => {
  const root = fixture(t)
  let mutations = 0
  const selection = coordinator({
    dialog: { showOpenDialog: async () => ({ canceled: false, filePaths: [root] }) },
    fs: {
      lstat: fs.promises.lstat,
      readdir: async (target, options) => {
        if (target === root) throw new Error(`permission denied: ${target}`)
        return fs.promises.readdir(target, options)
      },
    },
    client: { createFolder: async () => { mutations += 1 } },
    transferManager: { uploadFile: () => { mutations += 1 } },
  })

  const result = await selection.queue('folder', '', { sender: sender() })

  assert.strictEqual(result.ok, false)
  assert.strictEqual(result.code, 'upload_discovery_failed')
  assert.strictEqual(result.reason, 'upload folder could not be read')
  assert.strictEqual(mutations, 0)
  assertPathFree(result, root)
})

test('item folder rejection blocks its subtree while an independent sibling continues', async (t) => {
  const root = fixture(t)
  fs.mkdirSync(path.join(root, 'bad', 'child'), { recursive: true })
  fs.mkdirSync(path.join(root, 'good'))
  fs.writeFileSync(path.join(root, 'bad', 'child', 'blocked.txt'), 'x')
  fs.writeFileSync(path.join(root, 'good', 'queued.txt'), 'y')
  const mkdirs = []
  const queued = []
  const selection = coordinator({
    dialog: { showOpenDialog: async () => ({ canceled: false, filePaths: [root] }) },
    client: { createFolder: async (name, parentId) => {
      mkdirs.push([name, parentId])
      if (name === 'bad') {
        const error = new Error('provider rejected folder')
        error.status = 409
        error.code = 'api_http_409'
        throw error
      }
      return { id: `id-${name}`, parentId }
    } },
    transferManager: { uploadFile: (filePath, parentId) => {
      queued.push([path.basename(filePath), parentId])
      return 'queued'
    } },
  })

  const result = await selection.queue('folder', '', { sender: sender() })

  assert.strictEqual(result.ok, true)
  assert.deepStrictEqual(mkdirs.map((item) => item[0]), [path.basename(root), 'bad', 'good'])
  assert.deepStrictEqual(queued, [['queued.txt', 'id-good']])
  assert.strictEqual(result.value.failedFolders, 1)
  assert.strictEqual(result.value.unattemptedFolders, 1)
  assert.strictEqual(result.value.unattemptedFiles, 1)
  assert.strictEqual(result.value.queuedFiles, 1)
  assert.strictEqual(result.value.partial, true)
})

test('fatal folder uncertainty stops preparation, queues no files and preserves truthful created counts', async (t) => {
  const root = fixture(t)
  fs.mkdirSync(path.join(root, 'first'))
  fs.mkdirSync(path.join(root, 'second'))
  fs.writeFileSync(path.join(root, 'first', 'a.txt'), 'a')
  fs.writeFileSync(path.join(root, 'second', 'b.txt'), 'b')
  let calls = 0
  let queued = 0
  let stale = 0
  const selection = coordinator({
    dialog: { showOpenDialog: async () => ({ canceled: false, filePaths: [root] }) },
    client: { createFolder: async (name, parentId) => {
      calls += 1
      if (calls === 2) {
        const error = new Error('network uncertain')
        error.code = 'api_network_error'
        throw error
      }
      return { id: `id-${name}`, parentId }
    } },
    transferManager: { uploadFile: () => { queued += 1; return 'unexpected' } },
    markSearchStale: () => { stale += 1 },
  })

  const result = await selection.queue('folder', '', { sender: sender() })

  assert.strictEqual(result.ok, false)
  assert.strictEqual(result.code, 'api_network_error')
  assert.strictEqual(result.summary.createdFolders, 1)
  assert.strictEqual(result.summary.failedFolders, 1)
  assert.strictEqual(result.summary.unattemptedFolders, 1)
  assert.strictEqual(result.summary.unattemptedFiles, 2)
  assert.strictEqual(result.summary.stopped, true)
  assert.strictEqual(queued, 0)
  assert.strictEqual(stale, 1)
})

test('auth epoch change after the dialog prevents every mutation and reports a stable fatal result', async (t) => {
  const root = fixture(t)
  fs.writeFileSync(path.join(root, 'file.txt'), 'x')
  const session = auth(3)
  let queued = 0
  const selection = coordinator({
    auth: session,
    dialog: { showOpenDialog: async () => {
      session.authEpoch = 4
      return { canceled: false, filePaths: [path.join(root, 'file.txt')] }
    } },
    transferManager: { uploadFile: () => { queued += 1; return 'id' } },
  })

  const result = await selection.queue('files', '', { sender: sender() })

  assert.strictEqual(result.ok, false)
  assert.strictEqual(result.code, 'auth_session_changed')
  assert.strictEqual(result.summary.stopped, true)
  assert.strictEqual(queued, 0)
})

test('destroyed sender and duplicate submissions cannot continue the selection', async (t) => {
  const root = fixture(t)
  fs.writeFileSync(path.join(root, 'file.txt'), 'x')
  let release
  const gate = new Promise((resolve) => { release = resolve })
  const owner = sender()
  const selection = coordinator({
    dialog: { showOpenDialog: async () => {
      await gate
      return { canceled: false, filePaths: [path.join(root, 'file.txt')] }
    } },
    transferManager: { uploadFile: () => 'id' },
  })

  const first = selection.queue('files', '', { sender: owner })
  const duplicate = await selection.queue('files', '', { sender: owner })
  assert.strictEqual(duplicate.ok, false)
  assert.strictEqual(duplicate.code, 'upload_selection_busy')
  owner.destroyed = true
  release()
  const result = await first
  assert.strictEqual(result.ok, false)
  assert.strictEqual(result.code, 'upload_sender_destroyed')
  assert.strictEqual(result.summary.stopped, true)
})

test('kind and parent validation reject before opening a dialog', async () => {
  let dialogs = 0
  const selection = coordinator({ dialog: { showOpenDialog: async () => { dialogs += 1 } } })
  for (const [kind, parentId, code] of [
    ['other', '', 'upload_kind_invalid'],
    ['files', 'x'.repeat(1025), 'upload_parent_invalid'],
    ['folder', 'bad\u0000parent', 'upload_parent_invalid'],
  ]) {
    const result = await selection.queue(kind, parentId, { sender: sender() })
    assert.strictEqual(result.ok, false)
    assert.strictEqual(result.code, code)
  }
  assert.strictEqual(dialogs, 0)
})
