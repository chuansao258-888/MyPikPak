'use strict'

const fs = require('node:fs')
const path = require('node:path')
const TERMINAL = new Set(['complete', 'completed', 'failed', 'error', 'canceled', 'cancelled'])

class CloudTaskWatcher {
  constructor(options = {}) {
    this._listTasks = options.listTasks
    this._notify = typeof options.notify === 'function' ? options.notify : () => {}
    this._readPreferences = typeof options.readPreferences === 'function' ? options.readPreferences : () => ({})
    this._intervalMs = Number.isFinite(options.intervalMs) ? Math.max(1000, options.intervalMs) : 15000
    this._scope = ''
    this._generation = 0
    this._timer = null
    this._running = false
    this._seen = new Set()
    this._seenFile = options.seenFile || ''
    this._loadSeen()
  }

  start(accountScope, generation = 0) {
    this.stop()
    this._scope = String(accountScope || '')
    this._generation = generation
    this._loadSeen()
    this._running = !!this._scope && typeof this._listTasks === 'function'
    if (this._running) void this._poll()
  }

  stop() {
    this._running = false
    this._scope = ''
    this._generation += 1
    if (this._timer) clearTimeout(this._timer)
    this._timer = null
    this._seen.clear()
  }

  dispose() { this.stop() }

  wake() {
    if (this._scope && !this._running) { this._running = true; void this._poll() }
  }

  async _poll() {
    if (!this._running) return
    const scope = this._scope
    const generation = this._generation
    try {
      const tasks = await this._listTasks({ expectedAuthEpoch: this._generation })
      if (!this._running || scope !== this._scope || generation !== this._generation) return
      const prefs = this._readPreferences() || {}
      const hasActive = (Array.isArray(tasks) ? tasks : []).some(task => task && !TERMINAL.has(String(task.state || task.phase || '').toLowerCase()))
      for (const task of Array.isArray(tasks) ? tasks : []) {
        const state = String(task && (task.state || task.phase || '')).toLowerCase()
        if (!task || !task.id || !TERMINAL.has(state)) continue
        const key = `${this._scope}:${task.id}:${state}`
        if (this._seen.has(key)) continue
        this._seen.add(key)
        this._saveSeen()
        if ((state === 'complete' || state === 'completed') && prefs.notifyCloudComplete !== false) this._notify({ kind: 'cloud-complete', accountScope: this._scope, id: String(task.id), name: String(task.name || '') })
        if ((state === 'failed' || state === 'error' || state === 'canceled' || state === 'cancelled') && prefs.notifyCloudFail !== false) this._notify({ kind: 'cloud-fail', accountScope: this._scope, id: String(task.id), name: String(task.name || '') })
      }
      if (!hasActive) { this._running = false; this._timer = null; return }
    } catch (_) {}
    if (this._running) this._timer = setTimeout(() => void this._poll(), this._intervalMs)
  }

  _loadSeen() {
    if (!this._seenFile) return
    try {
      const value = JSON.parse(fs.readFileSync(this._seenFile, 'utf8'))
      this._seen = new Set(Array.isArray(value) ? value.filter(item => typeof item === 'string').slice(-2000) : [])
    } catch {}
  }

  _saveSeen() {
    if (!this._seenFile) return
    try {
      fs.mkdirSync(path.dirname(this._seenFile), { recursive: true })
      fs.writeFileSync(this._seenFile, JSON.stringify([...this._seen].slice(-2000)), 'utf8')
    } catch {}
  }
}

module.exports = { CloudTaskWatcher, TERMINAL }
