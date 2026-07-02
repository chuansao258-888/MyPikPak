'use strict'

// Minimal in-memory TokenStore for tests/tools that intentionally avoid
// Electron safeStorage. The app service registry uses TokenStore by default.
class MemoryTokenStore {
  constructor() {
    this._set = null
  }
  load() {
    return this._set
  }
  save(set) {
    this._set = set
  }
  clear() {
    this._set = null
  }
}

module.exports = { MemoryTokenStore }
