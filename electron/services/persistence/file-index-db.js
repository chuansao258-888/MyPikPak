'use strict'

const fs = require('node:fs')
const path = require('node:path')
const Database = require('better-sqlite3')
const { appDataRoot } = require('./app-data')

function defaultPath() {
  return path.join(appDataRoot(), 'fileindex.db')
}

function escapedLikePattern(keywords) {
  let pattern = '%'
  for (const ch of String(keywords || '')) {
    if (ch === '\\' || ch === '%' || ch === '_') pattern += '\\'
    pattern += ch
  }
  return `${pattern}%`
}

function text(value) {
  return value === undefined || value === null ? '' : String(value)
}

function integer(value) {
  const n = Number(value)
  return Number.isFinite(n) ? Math.trunc(n) : 0
}

function entryFromRow(row) {
  return {
    id: row.id || '',
    parentId: row.parent_id || '',
    name: row.name || '',
    kind: row.kind || '',
    mimeType: row.mime_type || '',
    size: integer(row.size),
    modified: integer(row.modified),
    starred: !!row.starred,
    thumbnailUrl: row.thumbnail_url || '',
  }
}

class FileIndexDb {
  constructor(dbPath) {
    this._dbPath = dbPath || defaultPath()
    this._db = null
  }

  path() {
    return this._dbPath
  }

  isOpen() {
    return !!this._db && this._db.open
  }

  open() {
    if (this.isOpen()) return true
    fs.mkdirSync(path.dirname(this._dbPath), { recursive: true })
    this._db = new Database(this._dbPath)
    this._ensureSchema()
    return true
  }

  close() {
    if (!this._db) return
    this._db.close()
    this._db = null
  }

  upsert(parentId, files, replaceParent = true) {
    this.open()
    const parent = text(parentId)
    const rows = Array.isArray(files) ? files : []
    const insert = this._db.prepare(
      'INSERT OR REPLACE INTO files ' +
        '(id, parent_id, name, kind, mime_type, size, modified, starred, thumbnail_url, cached_at) ' +
        'VALUES (@id, @parent_id, @name, @kind, @mime_type, @size, @modified, @starred, @thumbnail_url, @cached_at)'
    )
    const tx = this._db.transaction(() => {
      if (replaceParent) this._deleteChildren(parent)
      const cachedAt = Math.floor(Date.now() / 1000)
      for (const file of rows) {
        if (!file || !file.id) continue
        insert.run({
          id: text(file.id),
          parent_id: file.parentId ? text(file.parentId) : parent,
          name: text(file.name),
          kind: text(file.kind),
          mime_type: text(file.mimeType),
          size: integer(file.size),
          modified: integer(file.modified),
          starred: file.starred ? 1 : 0,
          thumbnail_url: text(file.thumbnailUrl),
          cached_at: cachedAt,
        })
      }
    })
    tx()
    return true
  }

  children(parentId) {
    this.open()
    return this._db.prepare(
      'SELECT id, parent_id, name, kind, mime_type, size, modified, starred, thumbnail_url ' +
        'FROM files WHERE parent_id = ? ' +
        "ORDER BY CASE WHEN kind = 'drive#folder' THEN 0 ELSE 1 END, name COLLATE NOCASE"
    ).all(text(parentId)).map(entryFromRow)
  }

  searchByName(keywords, limit, offset) {
    const safeLimit = integer(limit)
    const safeOffset = integer(offset)
    if (safeLimit <= 0 || safeOffset < 0) return []
    this.open()
    return this._db.prepare(
      'SELECT id, parent_id, name, kind, mime_type, size, modified, starred, thumbnail_url ' +
        "FROM files WHERE name LIKE ? ESCAPE '\\' " +
        "ORDER BY CASE WHEN kind = 'drive#folder' THEN 0 ELSE 1 END, name COLLATE NOCASE " +
        'LIMIT ? OFFSET ?'
    ).all(escapedLikePattern(keywords), safeLimit, safeOffset).map(entryFromRow)
  }

  invalidate(parentId) {
    this.open()
    this._deleteChildren(text(parentId))
    return true
  }

  clear() {
    this.open()
    this._db.prepare('DELETE FROM files').run()
    return true
  }

  _ensureSchema() {
    this._db.exec(
      'CREATE TABLE IF NOT EXISTS files (' +
        'id TEXT PRIMARY KEY,' +
        'parent_id TEXT NOT NULL,' +
        'name TEXT NOT NULL,' +
        'kind TEXT,' +
        'mime_type TEXT,' +
        'size INTEGER,' +
        'modified INTEGER,' +
        'starred INTEGER,' +
        'thumbnail_url TEXT,' +
        'cached_at INTEGER NOT NULL);' +
      'CREATE INDEX IF NOT EXISTS idx_files_parent_name ' +
        'ON files(parent_id, name COLLATE NOCASE);'
    )
  }

  _deleteChildren(parentId) {
    this._db.prepare('DELETE FROM files WHERE parent_id = ?').run(parentId)
  }
}

module.exports = { FileIndexDb, escapedLikePattern, defaultPath }
