'use strict'

const test = require('node:test')
const assert = require('node:assert')
const fs = require('node:fs')
const os = require('node:os')
const path = require('node:path')
const { PlaybackHistoryStore, MAX_ENTRIES } = require('../services/persistence/playback-history-store')

const SCOPE_A = 'a'.repeat(64)
const SCOPE_B = 'b'.repeat(64)

function fixture() {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'pikpak-history-'))
  return { root, store: new PlaybackHistoryStore(root) }
}

test('history records are account-scoped, replaced by file id, and contain only safe fields', async () => {
  const { root, store } = fixture()
  await store.record(SCOPE_A, {
    fileId: 'video-1', name: 'Movie', mimeType: 'video/mp4', position: 12,
    duration: 100, viewedAt: 1000, url: 'https://secret.example/token', localPath: 'C:\\secret.mkv',
  })
  await store.record(SCOPE_A, {
    fileId: 'video-1', name: 'Movie renamed', mimeType: 'video/mp4', position: 150,
    duration: 120, viewedAt: 2000,
  })
  await store.record(SCOPE_B, {
    fileId: 'other', name: 'Other', mimeType: 'video/webm', position: 1, duration: 2, viewedAt: 3000,
  })

  const entries = await store.list(SCOPE_A)
  assert.strictEqual(entries.length, 1)
  assert.deepStrictEqual(entries[0], {
    fileId: 'video-1', name: 'Movie renamed', mimeType: 'video/mp4',
    position: 120, duration: 120, viewedAt: 2000,
  })
  const persisted = fs.readFileSync(path.join(root, `${SCOPE_A}.json`), 'utf8')
  assert.doesNotMatch(persisted, /secret|localPath|url/)
  assert.deepStrictEqual((await store.list(SCOPE_B)).map((entry) => entry.fileId), ['other'])
})

test('missing and corrupt history return empty and reads enforce the 200-entry cap', async () => {
  const { root, store } = fixture()
  assert.deepStrictEqual(await store.list(SCOPE_A), [])
  fs.mkdirSync(root, { recursive: true })
  fs.writeFileSync(path.join(root, `${SCOPE_A}.json`), '{bad', 'utf8')
  assert.deepStrictEqual(await store.list(SCOPE_A), [])
  fs.writeFileSync(path.join(root, `${SCOPE_A}.json`), JSON.stringify(
    Array.from({ length: MAX_ENTRIES + 5 }, (_, index) => ({
      fileId: `v-${index}`, name: `Video ${index}`, mimeType: 'video/mp4',
      position: 0, duration: 1, viewedAt: index,
    }))
  ), 'utf8')
  const entries = await store.list(SCOPE_A)
  assert.strictEqual(entries.length, MAX_ENTRIES)
  assert.strictEqual(entries[0].fileId, `v-${MAX_ENTRIES + 4}`)
})

test('serialized clear wins over an earlier queued write and affects only one account', async () => {
  const { store } = fixture()
  const first = store.record(SCOPE_A, {
    fileId: 'a', name: 'A', mimeType: 'video/mp4', position: 1, duration: 2, viewedAt: 1,
  })
  const clear = store.clear(SCOPE_A)
  await Promise.all([first, clear])
  assert.deepStrictEqual(await store.list(SCOPE_A), [])
  await store.record(SCOPE_B, {
    fileId: 'b', name: 'B', mimeType: 'video/mp4', position: 1, duration: 2, viewedAt: 1,
  })
  await store.clear(SCOPE_A)
  assert.strictEqual((await store.list(SCOPE_B)).length, 1)
  assert.throws(() => store.list('../escape'), { code: 'history_account_required' })
})

test('filesystem write failures surface a stable history error', async () => {
  const rootFile = path.join(fs.mkdtempSync(path.join(os.tmpdir(), 'pikpak-history-failure-')), 'not-a-directory')
  fs.writeFileSync(rootFile, 'occupied', 'utf8')
  const store = new PlaybackHistoryStore(rootFile)
  await assert.rejects(store.record(SCOPE_A, {
    fileId: 'v', name: 'Video', mimeType: 'video/mp4', position: 0, duration: 1, viewedAt: 1,
  }), { code: 'history_write_failed' })
})
