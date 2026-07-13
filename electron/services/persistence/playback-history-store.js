'use strict'

const fs = require('node:fs')
const path = require('node:path')
const { appDataRoot } = require('./app-data')

const MAX_ENTRIES = 200

function historyError(message, code) {
  const error = new Error(message)
  error.code = code
  return error
}

function normalizeScope(value) {
  const scope = String(value || '')
  if (!/^[a-f0-9]{64}$/.test(scope)) {
    throw historyError('account scope is required', 'history_account_required')
  }
  return scope
}

function finiteNumber(value) {
  const number = Number(value)
  return Number.isFinite(number) ? number : 0
}

function normalizeRecord(value) {
  if (!value || typeof value !== 'object') return null
  const fileId = String(value.fileId || '').trim()
  if (!fileId) return null
  const duration = Math.max(0, finiteNumber(value.duration))
  return {
    fileId,
    name: String(value.name || '视频'),
    mimeType: String(value.mimeType || 'video/*'),
    position: Math.max(0, Math.min(duration || Number.MAX_SAFE_INTEGER, finiteNumber(value.position))),
    duration,
    viewedAt: Math.max(0, Math.trunc(finiteNumber(value.viewedAt))),
  }
}

class PlaybackHistoryStore {
  constructor(rootDir) {
    this._rootDir = rootDir || path.join(appDataRoot(), 'playback-history')
    this._chain = Promise.resolve()
    this._tempCounter = 0
  }

  list(accountScope) {
    const scope = normalizeScope(accountScope)
    return this._serialize(() => this._read(scope))
  }

  record(accountScope, value) {
    const scope = normalizeScope(accountScope)
    const record = normalizeRecord(value)
    if (!record) return Promise.reject(historyError('history record is invalid', 'history_record_invalid'))
    return this._serialize(async () => {
      const entries = await this._read(scope)
      const next = [record, ...entries.filter((entry) => entry.fileId !== record.fileId)]
        .sort((a, b) => b.viewedAt - a.viewedAt || a.fileId.localeCompare(b.fileId))
        .slice(0, MAX_ENTRIES)
      await this._write(scope, next)
      return record
    })
  }

  clear(accountScope) {
    const scope = normalizeScope(accountScope)
    return this._serialize(async () => {
      try {
        await fs.promises.unlink(this._filePath(scope))
      } catch (error) {
        if (!error || error.code !== 'ENOENT') throw historyError('playback history could not be cleared', 'history_clear_failed')
      }
      return { cleared: true }
    })
  }

  _serialize(operation) {
    const run = this._chain.then(operation, operation)
    this._chain = run.catch(() => {})
    return run
  }

  _filePath(scope) {
    return path.join(this._rootDir, `${scope}.json`)
  }

  async _read(scope) {
    let raw
    try {
      raw = await fs.promises.readFile(this._filePath(scope), 'utf8')
    } catch (error) {
      if (error && error.code === 'ENOENT') return []
      throw historyError('playback history could not be read', 'history_read_failed')
    }
    let parsed
    try {
      parsed = JSON.parse(raw)
    } catch {
      return []
    }
    if (!Array.isArray(parsed)) return []
    return parsed.map(normalizeRecord).filter(Boolean)
      .sort((a, b) => b.viewedAt - a.viewedAt || a.fileId.localeCompare(b.fileId))
      .slice(0, MAX_ENTRIES)
  }

  async _write(scope, entries) {
    const target = this._filePath(scope)
    const temporary = `${target}.${process.pid}.${++this._tempCounter}.tmp`
    try {
      await fs.promises.mkdir(this._rootDir, { recursive: true })
      await fs.promises.writeFile(temporary, JSON.stringify(entries, null, 2), 'utf8')
      await fs.promises.rename(temporary, target)
    } catch {
      throw historyError('playback history could not be saved', 'history_write_failed')
    } finally {
      await fs.promises.unlink(temporary).catch(() => {})
    }
  }
}

module.exports = {
  PlaybackHistoryStore,
  MAX_ENTRIES,
  normalizeRecord,
}
