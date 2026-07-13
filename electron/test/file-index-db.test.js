const test = require('node:test')
const assert = require('node:assert')
const fs = require('node:fs')
const os = require('node:os')
const path = require('node:path')
const Database = require('better-sqlite3')
const { FileIndexDb, escapedLikePattern } = require('../services/persistence/file-index-db')

function tempDb() {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'pikpak-file-index-'))
  return { dir, dbPath: path.join(dir, 'fileindex.db') }
}

test('escapedLikePattern escapes sqlite LIKE wildcards', () => {
  assert.strictEqual(escapedLikePattern('100%_\\done'), '%100\\%\\_\\\\done%')
})

test('upsert stores children in folder-first name order and invalidates a parent', () => {
  const { dbPath } = tempDb()
  const db = new FileIndexDb(dbPath)
  db.open()

  db.upsert('parent', [
    {
      id: 'file-1',
      parentId: 'parent',
      name: 'B file',
      kind: 'drive#file',
      mimeType: 'text/plain',
      size: 12,
      created: 50,
      modified: 100,
      starred: false,
      thumbnailUrl: 'https://thumb/1',
    },
    {
      id: 'folder-1',
      parentId: 'parent',
      name: 'A folder',
      kind: 'drive#folder',
      mimeType: '',
      size: 0,
      modified: 200,
      starred: true,
      thumbnailUrl: '',
    },
  ])

  const cached = db.children('parent')
  assert.strictEqual(cached.length, 2)
  assert.strictEqual(cached[0].kind, 'drive#folder')
  assert.strictEqual(cached[0].name, 'A folder')
  assert.strictEqual(cached[1].size, 12)
  assert.strictEqual(cached[1].created, 50)
  assert.strictEqual(cached[1].thumbnailUrl, 'https://thumb/1')

  db.invalidate('parent')
  assert.strictEqual(db.children('parent').length, 0)
  db.close()
})

test('upsert uses the parent argument when an entry parent is empty', () => {
  const { dbPath } = tempDb()
  const db = new FileIndexDb(dbPath)

  db.upsert('parent', [{ id: 'file-1', name: 'No parent in response', kind: 'drive#file' }])

  const cached = db.children('parent')
  assert.strictEqual(cached.length, 1)
  assert.strictEqual(cached[0].parentId, 'parent')
  db.close()
})

test('upsert skips entries without ids', () => {
  const { dbPath } = tempDb()
  const db = new FileIndexDb(dbPath)

  db.upsert('parent', [{ name: 'bad row', kind: 'drive#file' }])

  assert.strictEqual(db.children('parent').length, 0)
  db.close()
})

test('generational search only exposes a complete account-scoped generation', () => {
  const { dbPath } = tempDb()
  const db = new FileIndexDb(dbPath)

  const generation = db.beginSearchGeneration('scope-a')
  db.appendSearchFiles('scope-a', generation, 'parent-a', [
    {
      id: 'file-1',
      parentId: 'parent-a',
      name: 'Movie B',
      kind: 'drive#file',
      mimeType: 'video/mp4',
      size: 12,
      modified: 100,
      starred: false,
    },
    {
      id: 'folder-1',
      parentId: 'parent-a',
      name: 'Movie Folder',
      kind: 'drive#folder',
      modified: 200,
    },
  ])
  db.appendSearchFiles('scope-a', generation, 'parent-b', [
    {
      id: 'file-2',
      parentId: 'parent-b',
      name: 'another movie',
      kind: 'drive#file',
      mimeType: 'video/mp4',
      size: 42,
      modified: 300,
      starred: true,
    },
  ])

  assert.throws(() => db.querySearch('scope-a', 'movie', 2, 0), { code: 'index_not_ready' })
  db.completeSearchGeneration('scope-a', generation)

  const firstPage = db.querySearch('scope-a', 'movie', 2, 0)
  assert.strictEqual(firstPage.files.length, 2)
  assert.strictEqual(firstPage.files[0].id, 'folder-1')
  assert.strictEqual(firstPage.files[1].id, 'file-2')
  assert.strictEqual(firstPage.nextOffset, 2)
  assert.strictEqual(firstPage.status.status, 'ready')

  const secondPage = db.querySearch('scope-a', 'movie', 2, 2)
  assert.strictEqual(secondPage.files.length, 1)
  assert.strictEqual(secondPage.files[0].id, 'file-1')
  assert.strictEqual(secondPage.nextOffset, null)
  assert.throws(() => db.querySearch('scope-b', 'movie', 10, 0), { code: 'index_not_ready' })
  db.close()
})

test('generational search escapes LIKE wildcards', () => {
  const { dbPath } = tempDb()
  const db = new FileIndexDb(dbPath)
  const generation = db.beginSearchGeneration('scope')
  db.appendSearchFiles('scope', generation, 'parent', [
    {
      id: 'literal',
      parentId: 'parent',
      name: '100% done',
      kind: 'drive#file',
      mimeType: 'text/plain',
      size: 1,
      modified: 100,
    },
    {
      id: 'wildcard',
      parentId: 'parent',
      name: '1000 done',
      kind: 'drive#file',
      mimeType: 'text/plain',
      size: 1,
      modified: 100,
    },
  ])

  db.completeSearchGeneration('scope', generation)
  const matches = db.querySearch('scope', '100%', 10, 0).files
  assert.strictEqual(matches.length, 1)
  assert.strictEqual(matches[0].id, 'literal')
  db.close()
})

test('failed or cancelled rebuild keeps the previous complete generation', () => {
  const { dbPath } = tempDb()
  const db = new FileIndexDb(dbPath)

  const first = db.beginSearchGeneration('scope')
  db.appendSearchFiles('scope', first, '', [{ id: 'old', name: 'Movie old', kind: 'drive#file' }])
  db.completeSearchGeneration('scope', first)

  const second = db.beginSearchGeneration('scope')
  assert.ok(second > first)
  db.appendSearchFiles('scope', second, '', [{ id: 'partial', name: 'Movie partial', kind: 'drive#file' }])
  db.abandonSearchGeneration('scope', second, 'failed', 'api_http_500')

  assert.deepStrictEqual(db.querySearch('scope', 'Movie', 10, 0).files.map((file) => file.id), ['old'])
  const status = db.searchStatus('scope')
  assert.strictEqual(status.status, 'failed')
  assert.strictEqual(status.hasCompleteIndex, true)
  assert.strictEqual(status.lastErrorCode, 'api_http_500')
  db.close()
})

test('generation remains strictly increasing after a failed first build', () => {
  const { dbPath } = tempDb()
  const db = new FileIndexDb(dbPath)
  const first = db.beginSearchGeneration('scope')
  db.appendSearchFiles('scope', first, '', [{ id: 'partial', name: 'Partial', kind: 'drive#file' }])
  db.abandonSearchGeneration('scope', first, 'failed', 'api_http_500')

  const second = db.beginSearchGeneration('scope')
  assert.ok(second > first)
  db.abandonSearchGeneration('scope', second, 'failed', 'api_http_500')
  const third = db.beginSearchGeneration('scope')
  assert.ok(third > second)
  db.abandonSearchGeneration('scope', third, 'cancelled', 'index_cancelled')
  db.close()
})

test('interrupted generations are deleted and active data remains available', () => {
  const { dbPath } = tempDb()
  const db = new FileIndexDb(dbPath)
  const first = db.beginSearchGeneration('scope')
  db.appendSearchFiles('scope', first, '', [{ id: 'old', name: 'Movie old', kind: 'drive#file' }])
  db.completeSearchGeneration('scope', first)
  const second = db.beginSearchGeneration('scope')
  assert.ok(second > first)
  db.appendSearchFiles('scope', second, '', [{ id: 'partial', name: 'Movie partial', kind: 'drive#file' }])
  db.close()

  const reopened = new FileIndexDb(dbPath)
  assert.strictEqual(reopened.recoverInterruptedSearch('scope'), true)
  assert.deepStrictEqual(reopened.querySearch('scope', 'Movie', 10, 0).files.map((file) => file.id), ['old'])
  assert.strictEqual(reopened.searchStatus('scope').lastErrorCode, 'index_interrupted')
  reopened.close()
})

test('mark stale and clear search scope do not alter the browse cache', () => {
  const { dbPath } = tempDb()
  const db = new FileIndexDb(dbPath)
  db.upsert('parent', [{ id: 'browse', parentId: 'parent', name: 'Browse row', kind: 'drive#file' }])
  const generation = db.beginSearchGeneration('scope')
  db.appendSearchFiles('scope', generation, '', [{ id: 'search', name: 'Search row', kind: 'drive#file' }])
  db.completeSearchGeneration('scope', generation)

  assert.strictEqual(db.markSearchStale('scope'), true)
  assert.strictEqual(db.searchStatus('scope').status, 'stale')
  db.clearSearchScope('scope')

  assert.strictEqual(db.children('parent').length, 1)
  assert.strictEqual(db.searchStatus('scope').status, 'not_started')
  db.close()
})

test('recent and starred collections use active-generation metadata and stable pagination', () => {
  const { dbPath } = tempDb()
  const db = new FileIndexDb(dbPath)
  const generation = db.beginSearchGeneration('scope')
  db.appendSearchFiles('scope', generation, '', [
    { id: 'fallback', name: 'Fallback', kind: 'drive#file', created: 0, modified: 500, starred: false },
    { id: 'b', name: 'B', kind: 'drive#file', created: 400, modified: 450, starred: true },
    { id: 'a', name: 'A', kind: 'drive#file', created: 400, modified: 450, starred: true },
    { id: 'old', name: 'Old', kind: 'drive#file', created: 100, modified: 200, starred: false },
  ])
  assert.throws(() => db.queryCollection('scope', 'recent', 2, 0), { code: 'index_not_ready' })
  db.completeSearchGeneration('scope', generation)

  const first = db.queryCollection('scope', 'recent', 2, 0)
  assert.deepStrictEqual(first.files.map((file) => file.id), ['fallback', 'a'])
  assert.strictEqual(first.nextOffset, 2)
  assert.deepStrictEqual(db.queryCollection('scope', 'recent', 2, 2).files.map((file) => file.id), ['b', 'old'])
  assert.deepStrictEqual(db.queryCollection('scope', 'starred', 10, 0).files.map((file) => file.id), ['a', 'b'])
  assert.strictEqual(db.querySearch('scope', 'A', 10, 0).files[0].starred, true)
  assert.strictEqual(db.patchSearchStarred('scope', 'a', false), true)
  assert.deepStrictEqual(db.queryCollection('scope', 'starred', 10, 0).files.map((file) => file.id), ['b'])
  db.close()
})

test('old global-index schema migrates once and invalidates incompatible generations', () => {
  const { dbPath } = tempDb()
  const legacy = new Database(dbPath)
  legacy.exec(
    'CREATE TABLE search_files (' +
      'account_scope TEXT NOT NULL, generation INTEGER NOT NULL, id TEXT NOT NULL, ' +
      "parent_id TEXT NOT NULL DEFAULT '', name TEXT NOT NULL DEFAULT '', kind TEXT NOT NULL DEFAULT '', " +
      "size TEXT NOT NULL DEFAULT '', mime_type TEXT NOT NULL DEFAULT '', modified_time TEXT NOT NULL DEFAULT '', " +
      'PRIMARY KEY (account_scope, generation, id));' +
    'CREATE TABLE search_index_meta (' +
      'account_scope TEXT PRIMARY KEY, active_generation INTEGER, building_generation INTEGER, status TEXT NOT NULL, ' +
      'discovered_folder_count INTEGER NOT NULL DEFAULT 0, indexed_file_count INTEGER NOT NULL DEFAULT 0, ' +
      'started_at TEXT, completed_at TEXT, updated_at TEXT NOT NULL, last_error_code TEXT);' +
    "INSERT INTO search_files(account_scope,generation,id,name) VALUES('scope',1,'legacy','Legacy');" +
    "INSERT INTO search_index_meta(account_scope,active_generation,status,updated_at) VALUES('scope',1,'ready','2026-01-01T00:00:00.000Z');"
  )
  legacy.close()

  const db = new FileIndexDb(dbPath)
  db.open()
  assert.strictEqual(db.searchStatus('scope').status, 'not_started')
  assert.throws(() => db.queryCollection('scope', 'recent', 10, 0), { code: 'index_not_ready' })
  const columns = new Database(dbPath, { readonly: true })
  const names = columns.prepare('PRAGMA table_info(search_files)').all().map((row) => row.name)
  columns.close()
  assert.ok(names.includes('created_time'))
  assert.ok(names.includes('starred'))
  db.close()

  const reopened = new FileIndexDb(dbPath)
  reopened.open()
  assert.strictEqual(reopened.searchStatus('scope').status, 'not_started')
  reopened.close()
})

test('star patches affect only the active generation and report missing ids', () => {
  const { dbPath } = tempDb()
  const db = new FileIndexDb(dbPath)
  const active = db.beginSearchGeneration('scope')
  db.appendSearchFiles('scope', active, '', [{ id: 'file', name: 'File', starred: true }])
  db.completeSearchGeneration('scope', active)
  const building = db.beginSearchGeneration('scope')
  db.appendSearchFiles('scope', building, '', [{ id: 'file', name: 'File', starred: true }])
  assert.strictEqual(db.patchSearchStarred('scope', 'missing', true), false)
  assert.strictEqual(db.patchSearchStarred('scope', 'file', false), true)
  assert.deepStrictEqual(db.queryCollection('scope', 'starred', 10, 0).files, [])
  db.abandonSearchGeneration('scope', building, 'cancelled', 'index_cancelled')
  assert.deepStrictEqual(db.queryCollection('scope', 'starred', 10, 0).files, [])
  db.close()
})
