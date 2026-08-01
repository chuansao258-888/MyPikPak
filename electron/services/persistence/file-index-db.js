'use strict'

const fs = require('node:fs')
const path = require('node:path')
const Database = require('better-sqlite3')
const { appDataRoot } = require('./app-data')

function defaultPath() {
  return path.join(appDataRoot(), 'fileindex.db')
}

function fileBytes(filePath) {
  try {
    const stat = fs.statSync(filePath)
    return stat.isFile() ? stat.size : 0
  } catch {
    return 0
  }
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
    created: integer(row.created),
    modified: integer(row.modified),
    starred: !!row.starred,
    thumbnailUrl: row.thumbnail_url || '',
  }
}

function searchEntryFromRow(row) {
  return {
    id: row.id || '',
    parentId: row.parent_id || '',
    name: row.name || '',
    kind: row.kind || '',
    mimeType: row.mime_type || '',
    size: integer(row.size),
    created: integer(row.created_time),
    modified: integer(row.modified_time),
    starred: !!row.starred,
    thumbnailUrl: '',
  }
}

function indexError(message, code) {
  const error = new Error(message)
  error.code = code
  return error
}

function nowIso() {
  return new Date().toISOString()
}

function nowIsoAtLeast(floor) {
  return new Date(Math.max(Date.now(), integer(floor))).toISOString()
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
        '(id, parent_id, name, kind, mime_type, size, created, modified, starred, thumbnail_url, cached_at) ' +
        'VALUES (@id, @parent_id, @name, @kind, @mime_type, @size, @created, @modified, @starred, @thumbnail_url, @cached_at)'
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
          created: integer(file.created),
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
      'SELECT id, parent_id, name, kind, mime_type, size, created, modified, starred, thumbnail_url ' +
        'FROM files WHERE parent_id = ? ' +
        "ORDER BY CASE WHEN kind = 'drive#folder' THEN 0 ELSE 1 END, name COLLATE NOCASE"
    ).all(text(parentId)).map(entryFromRow)
  }

  invalidate(parentId) {
    this.open()
    this._deleteChildren(text(parentId))
    return true
  }

  clear() {
    this.open()
    try {
      this._db.prepare('DELETE FROM files').run()
      this._db.pragma('wal_checkpoint(TRUNCATE)')
      this._db.exec('VACUUM')
    } catch {
      // A failed VACUUM can leave an open handle or sidecar behind. Rebuild
      // only this database and its exact SQLite companions; never sweep a
      // directory by suffix.
      this.close()
      for (const file of [this._dbPath, `${this._dbPath}-wal`, `${this._dbPath}-shm`]) {
        try { fs.unlinkSync(file) } catch (error) {
          if (!error || error.code !== 'ENOENT') throw error
        }
      }
      this.open()
    }
    return true
  }

  cacheStats() {
    const indexBytes = [this._dbPath, `${this._dbPath}-wal`, `${this._dbPath}-shm`]
      .reduce((total, file) => total + fileBytes(file), 0)
    return { indexBytes, thumbnailBytes: 0, totalBytes: indexBytes }
  }

  searchStatus(accountScope) {
    this.open()
    const scope = text(accountScope)
    if (!scope) throw indexError('account scope is required', 'index_account_required')
    const row = this._db.prepare(
      'SELECT account_scope, active_generation, building_generation, status, ' +
        'discovered_folder_count, indexed_file_count, started_at, completed_at, updated_at, last_error_code ' +
        'FROM search_index_meta WHERE account_scope = ?'
    ).get(scope)
    if (!row) {
      return {
        status: 'not_started',
        hasCompleteIndex: false,
        has_complete_index: false,
        activeGeneration: null,
        buildingGeneration: null,
        discoveredFolderCount: 0,
        indexedFileCount: 0,
        startedAt: '',
        completedAt: '',
        updatedAt: '',
        lastErrorCode: '',
      }
    }
    return {
      status: row.status,
      hasCompleteIndex: row.active_generation !== null,
      has_complete_index: row.active_generation !== null,
      activeGeneration: row.active_generation,
      buildingGeneration: row.building_generation,
      discoveredFolderCount: integer(row.discovered_folder_count),
      indexedFileCount: integer(row.indexed_file_count),
      startedAt: row.started_at || '',
      completedAt: row.completed_at || '',
      updatedAt: row.updated_at || '',
      lastErrorCode: row.last_error_code || '',
    }
  }

  recoverInterruptedSearch(accountScope) {
    this.open()
    const scope = text(accountScope)
    if (!scope) throw indexError('account scope is required', 'index_account_required')
    const tx = this._db.transaction(() => {
      const row = this._db.prepare(
        'SELECT building_generation FROM search_index_meta WHERE account_scope = ?'
      ).get(scope)
      if (!row || row.building_generation === null) return false
      this._db.prepare('DELETE FROM search_files WHERE account_scope = ? AND generation = ?')
        .run(scope, row.building_generation)
      this._db.prepare(
        "UPDATE search_index_meta SET building_generation = NULL, status = 'failed', " +
          'updated_at = ?, last_error_code = ? WHERE account_scope = ?'
      ).run(nowIsoAtLeast(row.building_generation), 'index_interrupted', scope)
      return true
    })
    return tx()
  }

  beginSearchGeneration(accountScope) {
    this.open()
    const scope = text(accountScope)
    if (!scope) throw indexError('account scope is required', 'index_account_required')
    const tx = this._db.transaction(() => {
      const current = this._db.prepare(
        'SELECT active_generation, building_generation, completed_at, updated_at ' +
          'FROM search_index_meta WHERE account_scope = ?'
      ).get(scope)
      if (current && current.building_generation !== null) {
        throw indexError('search index build already in progress', 'index_build_in_progress')
      }
      const maxRow = this._db.prepare(
        'SELECT MAX(generation) AS max_generation FROM search_files WHERE account_scope = ?'
      ).get(scope)
      const generation = Math.max(
        integer(current && current.active_generation),
        integer(maxRow && maxRow.max_generation),
        Number.isFinite(Date.parse(current && current.updated_at || ''))
          ? Date.parse(current.updated_at)
          : 0
      ) + 1
      const timestamp = nowIsoAtLeast(generation)
      this._db.prepare(
        'INSERT INTO search_index_meta ' +
          '(account_scope, active_generation, building_generation, status, discovered_folder_count, ' +
          'indexed_file_count, started_at, completed_at, updated_at, last_error_code) ' +
          'VALUES (?, ?, ?, ?, 0, 0, ?, ?, ?, ?) ' +
          'ON CONFLICT(account_scope) DO UPDATE SET building_generation = excluded.building_generation, ' +
          'status = excluded.status, discovered_folder_count = 0, indexed_file_count = 0, ' +
          'started_at = excluded.started_at, updated_at = excluded.updated_at, last_error_code = NULL'
      ).run(
        scope,
        current && current.active_generation !== null ? current.active_generation : null,
        generation,
        'building',
        timestamp,
        current && current.completed_at ? current.completed_at : null,
        timestamp,
        null
      )
      return generation
    })
    return tx()
  }

  appendSearchFiles(accountScope, generation, parentId, files) {
    this.open()
    const scope = text(accountScope)
    const gen = integer(generation)
    const parent = text(parentId)
    const rows = Array.isArray(files) ? files : []
    const tx = this._db.transaction(() => {
      this._assertBuilding(scope, gen)
      const insert = this._db.prepare(
        'INSERT OR REPLACE INTO search_files ' +
          '(account_scope, generation, id, parent_id, name, kind, size, mime_type, created_time, modified_time, starred) ' +
          'VALUES (@account_scope, @generation, @id, @parent_id, @name, @kind, @size, @mime_type, @created_time, @modified_time, @starred)'
      )
      let inserted = 0
      for (const file of rows) {
        if (!file || !file.id) continue
        insert.run({
          account_scope: scope,
          generation: gen,
          id: text(file.id),
          parent_id: file.parentId ? text(file.parentId) : parent,
          name: text(file.name),
          kind: text(file.kind),
          size: text(file.size),
          mime_type: text(file.mimeType),
          created_time: text(file.created),
          modified_time: text(file.modified),
          starred: file.starred ? 1 : 0,
        })
        inserted += 1
      }
      return inserted
    })
    return tx()
  }

  updateSearchProgress(accountScope, generation, progress = {}) {
    this.open()
    const scope = text(accountScope)
    const gen = integer(generation)
    this._assertBuilding(scope, gen)
    const result = this._db.prepare(
      'UPDATE search_index_meta SET discovered_folder_count = ?, indexed_file_count = ?, updated_at = ? ' +
        'WHERE account_scope = ? AND building_generation = ?'
    ).run(
      Math.max(0, integer(progress.discoveredFolderCount)),
      Math.max(0, integer(progress.indexedFileCount)),
      nowIsoAtLeast(gen),
      scope,
      gen
    )
    return result.changes === 1
  }

  completeSearchGeneration(accountScope, generation) {
    this.open()
    const scope = text(accountScope)
    const gen = integer(generation)
    const tx = this._db.transaction(() => {
      this._assertBuilding(scope, gen)
      const timestamp = nowIsoAtLeast(gen)
      this._db.prepare(
        "UPDATE search_index_meta SET active_generation = ?, building_generation = NULL, status = 'ready', " +
          'completed_at = ?, updated_at = ?, last_error_code = NULL ' +
          'WHERE account_scope = ? AND building_generation = ?'
      ).run(gen, timestamp, timestamp, scope, gen)
      this._db.prepare('DELETE FROM search_files WHERE account_scope = ? AND generation <> ?').run(scope, gen)
      return this.searchStatus(scope)
    })
    return tx()
  }

  abandonSearchGeneration(accountScope, generation, status, errorCode = '') {
    this.open()
    const scope = text(accountScope)
    const gen = integer(generation)
    if (status !== 'cancelled' && status !== 'failed') {
      throw indexError('invalid abandoned index status', 'index_status_invalid')
    }
    const tx = this._db.transaction(() => {
      this._db.prepare('DELETE FROM search_files WHERE account_scope = ? AND generation = ?').run(scope, gen)
      const result = this._db.prepare(
        'UPDATE search_index_meta SET building_generation = NULL, status = ?, updated_at = ?, last_error_code = ? ' +
          'WHERE account_scope = ? AND building_generation = ?'
      ).run(status, nowIsoAtLeast(gen), text(errorCode), scope, gen)
      return result.changes === 1
    })
    return tx()
  }

  markSearchStale(accountScope) {
    this.open()
    const scope = text(accountScope)
    const result = this._db.prepare(
      "UPDATE search_index_meta SET status = 'stale', updated_at = ? " +
        'WHERE account_scope = ? AND active_generation IS NOT NULL AND building_generation IS NULL'
    ).run(nowIso(), scope)
    return result.changes === 1
  }

  querySearch(accountScope, keywords, limit = 100, offset = 0) {
    this.open()
    const scope = text(accountScope)
    const safeLimit = integer(limit)
    const safeOffset = integer(offset)
    if (!scope) throw indexError('account scope is required', 'index_account_required')
    if (safeLimit <= 0 || safeLimit > 500 || safeOffset < 0) {
      throw indexError('invalid search pagination', 'index_pagination_invalid')
    }
    const status = this.searchStatus(scope)
    if (!status.hasCompleteIndex) throw indexError('search index is not ready', 'index_not_ready')
    const rows = this._db.prepare(
      'SELECT id, parent_id, name, kind, size, mime_type, created_time, modified_time, starred FROM search_files ' +
        "WHERE account_scope = ? AND generation = ? AND name LIKE ? ESCAPE '\\' " +
        "ORDER BY CASE WHEN kind = 'drive#folder' THEN 0 ELSE 1 END, name COLLATE NOCASE, id " +
        'LIMIT ? OFFSET ?'
    ).all(scope, status.activeGeneration, escapedLikePattern(keywords), safeLimit + 1, safeOffset)
    const hasMore = rows.length > safeLimit
    const files = rows.slice(0, safeLimit).map(searchEntryFromRow)
    return {
      files,
      nextOffset: hasMore ? safeOffset + files.length : null,
      status,
    }
  }

  queryCollection(accountScope, collection, limit = 100, offset = 0) {
    this.open()
    const scope = text(accountScope)
    const safeLimit = integer(limit)
    const safeOffset = integer(offset)
    if (!scope) throw indexError('account scope is required', 'index_account_required')
    if (collection !== 'recent' && collection !== 'starred') {
      throw indexError('invalid file collection', 'index_collection_invalid')
    }
    if (safeLimit <= 0 || safeLimit > 500 || safeOffset < 0) {
      throw indexError('invalid search pagination', 'index_pagination_invalid')
    }
    const status = this.searchStatus(scope)
    if (!status.hasCompleteIndex) throw indexError('search index is not ready', 'index_not_ready')
    const starredClause = collection === 'starred' ? ' AND starred = 1' : ''
    const rows = this._db.prepare(
      'SELECT id, parent_id, name, kind, size, mime_type, created_time, modified_time, starred ' +
        'FROM search_files WHERE account_scope = ? AND generation = ?' + starredClause + ' ' +
        'ORDER BY CASE WHEN CAST(created_time AS INTEGER) > 0 THEN CAST(created_time AS INTEGER) ' +
          'ELSE CAST(modified_time AS INTEGER) END DESC, CAST(modified_time AS INTEGER) DESC, id ' +
        'LIMIT ? OFFSET ?'
    ).all(scope, status.activeGeneration, safeLimit + 1, safeOffset)
    const hasMore = rows.length > safeLimit
    const files = rows.slice(0, safeLimit).map(searchEntryFromRow)
    return {
      files,
      nextOffset: hasMore ? safeOffset + files.length : null,
      status,
    }
  }

  patchSearchStarred(accountScope, fileId, starred) {
    this.open()
    const scope = text(accountScope)
    const id = text(fileId)
    if (!scope) throw indexError('account scope is required', 'index_account_required')
    if (!id) throw indexError('file id is required', 'index_file_required')
    const status = this.searchStatus(scope)
    if (!status.hasCompleteIndex) return false
    const result = this._db.prepare(
      'UPDATE search_files SET starred = ? WHERE account_scope = ? AND generation = ? AND id = ?'
    ).run(starred ? 1 : 0, scope, status.activeGeneration, id)
    return result.changes === 1
  }

  clearSearchScope(accountScope) {
    this.open()
    const scope = text(accountScope)
    const tx = this._db.transaction(() => {
      this._db.prepare('DELETE FROM search_files WHERE account_scope = ?').run(scope)
      this._db.prepare('DELETE FROM search_index_meta WHERE account_scope = ?').run(scope)
    })
    tx()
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
        'created INTEGER,' +
        'modified INTEGER,' +
        'starred INTEGER,' +
        'thumbnail_url TEXT,' +
        'cached_at INTEGER NOT NULL);' +
      'CREATE INDEX IF NOT EXISTS idx_files_parent_name ' +
        'ON files(parent_id, name COLLATE NOCASE);' +
      'CREATE TABLE IF NOT EXISTS search_files (' +
        'account_scope TEXT NOT NULL,' +
        'generation INTEGER NOT NULL,' +
        'id TEXT NOT NULL,' +
        "parent_id TEXT NOT NULL DEFAULT ''," +
        "name TEXT NOT NULL DEFAULT ''," +
        "kind TEXT NOT NULL DEFAULT ''," +
        "size TEXT NOT NULL DEFAULT ''," +
        "mime_type TEXT NOT NULL DEFAULT ''," +
        "created_time TEXT NOT NULL DEFAULT ''," +
        "modified_time TEXT NOT NULL DEFAULT ''," +
        'starred INTEGER NOT NULL DEFAULT 0,' +
        'PRIMARY KEY (account_scope, generation, id));' +
      'CREATE INDEX IF NOT EXISTS search_files_name_idx ' +
        'ON search_files(account_scope, generation, name COLLATE NOCASE);' +
      'CREATE INDEX IF NOT EXISTS search_files_parent_idx ' +
        'ON search_files(account_scope, generation, parent_id);' +
      'CREATE TABLE IF NOT EXISTS search_index_meta (' +
        'account_scope TEXT PRIMARY KEY,' +
        'active_generation INTEGER,' +
        'building_generation INTEGER,' +
        'status TEXT NOT NULL CHECK(status IN ' +
          "('not_started','building','ready','cancelled','failed','stale'))," +
        'discovered_folder_count INTEGER NOT NULL DEFAULT 0,' +
        'indexed_file_count INTEGER NOT NULL DEFAULT 0,' +
        'started_at TEXT,' +
        'completed_at TEXT,' +
        'updated_at TEXT NOT NULL,' +
        'last_error_code TEXT);'
    )
    this._migrateSchema()
  }

  _migrateSchema() {
    const filesColumns = new Set(this._db.prepare('PRAGMA table_info(files)').all().map((row) => row.name))
    if (!filesColumns.has('created')) this._db.exec('ALTER TABLE files ADD COLUMN created INTEGER')

    const searchColumns = new Set(this._db.prepare('PRAGMA table_info(search_files)').all().map((row) => row.name))
    const missingCreated = !searchColumns.has('created_time')
    const missingStarred = !searchColumns.has('starred')
    if (!missingCreated && !missingStarred) return
    const migrate = this._db.transaction(() => {
      if (missingCreated) {
        this._db.exec("ALTER TABLE search_files ADD COLUMN created_time TEXT NOT NULL DEFAULT ''")
      }
      if (missingStarred) {
        this._db.exec('ALTER TABLE search_files ADD COLUMN starred INTEGER NOT NULL DEFAULT 0')
      }
      this._db.prepare('DELETE FROM search_files').run()
      this._db.prepare('DELETE FROM search_index_meta').run()
    })
    migrate()
  }

  _assertBuilding(accountScope, generation) {
    const row = this._db.prepare(
      'SELECT building_generation FROM search_index_meta WHERE account_scope = ?'
    ).get(accountScope)
    if (!row || row.building_generation !== generation) {
      throw indexError('search index generation is not active', 'index_generation_mismatch')
    }
  }

  _deleteChildren(parentId) {
    this._db.prepare('DELETE FROM files WHERE parent_id = ?').run(parentId)
  }
}

module.exports = { FileIndexDb, escapedLikePattern, defaultPath }
