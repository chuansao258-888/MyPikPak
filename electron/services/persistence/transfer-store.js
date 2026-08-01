'use strict'

const fs = require('node:fs')
const path = require('node:path')
const { appDataRoot } = require('./app-data')

const DIRECTIONS = new Set(['down', 'up'])
const STATES = new Set(['queued', 'running', 'paused', 'finished', 'failed', 'canceled'])

function transferError(message, code) {
  const error = new Error(message)
  error.code = code
  return error
}

function normalizeScope(value) {
  const scope = String(value || '')
  if (!/^[a-f0-9]{64}$/.test(scope)) {
    throw transferError('account scope is required', 'transfer_account_required')
  }
  return scope
}

function safeNumber(value) {
  const number = Number(value)
  return Number.isSafeInteger(number) && number >= 0 ? number : 0
}

function normalizeRecord(value) {
  if (!value || typeof value !== 'object') return null
  const id = String(value.id || '').trim()
  const direction = String(value.direction || '')
  const accountScope = String(value.accountScope || '')
  if (!id || !DIRECTIONS.has(direction) || !STATES.has(String(value.state || '')) ||
      !/^[a-f0-9]{64}$/.test(accountScope)) return null

  const record = {
    id,
    direction,
    name: String(value.name || ''),
    state: String(value.state),
    total: safeNumber(value.total),
    done: Math.min(safeNumber(value.done), safeNumber(value.total)),
    createdAt: safeNumber(value.createdAt),
    accountScope,
  }
  if (direction === 'down') {
    record.fileId = String(value.fileId || '')
    record.destPath = String(value.destPath || '')
    record.stagingPath = String(value.stagingPath || '')
  } else {
    record.sourcePath = String(value.sourcePath || '')
    record.sourceSize = safeNumber(value.sourceSize)
    record.parentId = String(value.parentId || '')
  }
  return record
}

class TransferStore {
  constructor(rootDir) {
    this._rootDir = rootDir || path.join(appDataRoot(), 'transfers')
    this._chain = Promise.resolve()
    this._tempCounter = 0
  }

  list(accountScope) {
    const scope = normalizeScope(accountScope)
    return this._serialize(() => this._read(scope))
  }

  upsert(accountScope, value) {
    const scope = normalizeScope(accountScope)
    const record = normalizeRecord({ ...value, accountScope: scope })
    if (!record) return Promise.reject(transferError('transfer record is invalid', 'transfer_record_invalid'))
    return this._serialize(async () => {
      const records = await this._read(scope)
      const index = records.findIndex((item) => item.id === record.id)
      if (index >= 0) records[index] = record
      else records.push(record)
      await this._write(scope, records)
      return record
    })
  }

  remove(accountScope, id) {
    const scope = normalizeScope(accountScope)
    const target = String(id || '')
    return this._serialize(async () => {
      const records = await this._read(scope)
      const next = records.filter((item) => item.id !== target)
      if (next.length !== records.length) await this._write(scope, next)
      return { removed: records.length !== next.length }
    })
  }

  drain() {
    return this._chain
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
      throw transferError('transfer records could not be read', 'transfer_read_failed')
    }
    let parsed
    try {
      parsed = JSON.parse(raw)
    } catch {
      return []
    }
    if (!Array.isArray(parsed)) return []
    return parsed.map(normalizeRecord).filter((record) => record && record.accountScope === scope)
  }

  async _write(scope, records) {
    const target = this._filePath(scope)
    const temporary = `${target}.${process.pid}.${++this._tempCounter}.tmp`
    try {
      await fs.promises.mkdir(this._rootDir, { recursive: true })
      await fs.promises.writeFile(temporary, JSON.stringify(records), 'utf8')
      await fs.promises.rename(temporary, target)
    } catch {
      throw transferError('transfer records could not be saved', 'transfer_write_failed')
    } finally {
      await fs.promises.unlink(temporary).catch(() => {})
    }
  }
}

module.exports = {
  TransferStore,
  normalizeRecord,
}
