const test = require('node:test')
const assert = require('node:assert')
const fs = require('node:fs')
const os = require('node:os')
const path = require('node:path')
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

test('searchByName orders folders first and paginates', () => {
  const { dbPath } = tempDb()
  const db = new FileIndexDb(dbPath)

  db.upsert('parent-a', [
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
  db.upsert('parent-b', [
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

  const firstPage = db.searchByName('movie', 2, 0)
  assert.strictEqual(firstPage.length, 2)
  assert.strictEqual(firstPage[0].id, 'folder-1')
  assert.strictEqual(firstPage[1].id, 'file-2')

  const secondPage = db.searchByName('movie', 2, 2)
  assert.strictEqual(secondPage.length, 1)
  assert.strictEqual(secondPage[0].id, 'file-1')
  db.close()
})

test('searchByName escapes LIKE wildcards', () => {
  const { dbPath } = tempDb()
  const db = new FileIndexDb(dbPath)
  db.upsert('parent', [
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

  const matches = db.searchByName('100%', 10, 0)
  assert.strictEqual(matches.length, 1)
  assert.strictEqual(matches[0].id, 'literal')
  db.close()
})

test('searchByName rejects invalid pagination like the Qt implementation', () => {
  const { dbPath } = tempDb()
  const db = new FileIndexDb(dbPath)

  db.upsert('parent', [{ id: 'file-1', parentId: 'parent', name: 'Movie', kind: 'drive#file' }])

  assert.deepStrictEqual(db.searchByName('Movie', 0, 0), [])
  assert.deepStrictEqual(db.searchByName('Movie', 10, -1), [])
  db.close()
})

test('clear removes all cached file-index rows', () => {
  const { dbPath } = tempDb()
  const db = new FileIndexDb(dbPath)
  db.upsert('parent', [{ id: 'file-1', parentId: 'parent', name: 'Movie', kind: 'drive#file' }])

  db.clear()

  assert.deepStrictEqual(db.searchByName('Movie', 10, 0), [])
  db.close()
})
