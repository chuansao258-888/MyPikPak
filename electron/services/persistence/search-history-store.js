'use strict'
const fs = require('node:fs')
const path = require('node:path')
const { appDataRoot } = require('./app-data')
const MAX_ENTRIES = 50
function scopeOf(value) { const scope = String(value || ''); if (!/^[a-f0-9]{64}$/.test(scope)) { const e = new Error('account scope is required'); e.code = 'history_account_required'; throw e }; return scope }
class SearchHistoryStore {
  constructor(rootDir) { this.rootDir = rootDir || path.join(appDataRoot(), 'search-history'); this.chain = Promise.resolve() }
  _file(scope) { return path.join(this.rootDir, `${scopeOf(scope)}.json`) }
  _serialize(fn) { const run = this.chain.then(fn, fn); this.chain = run.catch(() => {}); return run }
  async _read(scope) { try { const parsed = JSON.parse(await fs.promises.readFile(this._file(scope), 'utf8')); return Array.isArray(parsed) ? parsed.map(v => String(v || '').trim()).filter(Boolean).slice(0, MAX_ENTRIES) : [] } catch (e) { return e && e.code === 'ENOENT' ? [] : [] } }
  async list(scope) { return this._serialize(() => this._read(scope)) }
  async add(scope, value) { const text = String(value || '').trim(); if (!text) return []; return this._serialize(async () => { const items = await this._read(scope); const next = [text, ...items.filter(v => v.toLowerCase() !== text.toLowerCase())].slice(0, MAX_ENTRIES); const file = this._file(scope); const tmp = `${file}.${process.pid}.tmp`; try { await fs.promises.mkdir(this.rootDir, { recursive: true }); await fs.promises.writeFile(tmp, JSON.stringify(next), 'utf8'); await fs.promises.rename(tmp, file) } catch {} finally { await fs.promises.unlink(tmp).catch(() => {}) }; return next }) }
  async clear(scope) { return this._serialize(async () => { await fs.promises.unlink(this._file(scope)).catch(() => {}); return { cleared: true } }) }
}
module.exports = { SearchHistoryStore, MAX_ENTRIES }
