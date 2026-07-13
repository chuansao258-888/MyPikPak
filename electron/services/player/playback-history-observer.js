'use strict'

const { accountScopeFromAccessToken } = require('../search/global-file-indexer')

class PlaybackHistoryObserver {
  constructor(options = {}) {
    if (!options.store) throw new Error('playback history store is required')
    if (!options.auth) throw new Error('playback history auth is required')
    this._store = options.store
    this._auth = options.auth
    this._player = options.player || null
    this._writeIntervalMs = Math.max(1, Number(options.writeIntervalMs) || 15000)
    this._now = options.now || Date.now
    this._setTimeout = options.setTimeout || setTimeout
    this._clearTimeout = options.clearTimeout || clearTimeout
    this._generation = 0
    this._current = null
    this._timer = null
    this._lastWriteAt = 0
    this._onEvent = (event) => this.handle(event)
    this._unsubscribeAuth = typeof this._auth.onSessionChanged === 'function'
      ? this._auth.onSessionChanged(() => this.invalidate())
      : null
    if (this._player && typeof this._player.on === 'function') this._player.on('event', this._onEvent)
  }

  accountScope() {
    const scope = accountScopeFromAccessToken(this._auth.accessToken)
    if (!scope) {
      const error = new Error('not signed in')
      error.code = 'not_signed_in'
      throw error
    }
    return scope
  }

  list() {
    return this._store.list(this.accountScope())
  }

  async clear() {
    const scope = this.accountScope()
    this.invalidate()
    return this._store.clear(scope)
  }

  handle(event = {}) {
    if (event.type === 'started') {
      this.flush({ release: true }).catch(() => {})
      this._capture(event.snapshot)
      if (this._current) this._persistCurrent().catch(() => {})
      return
    }
    if (!this._current) return
    if (!this._sessionMatches()) {
      this.invalidate()
      return
    }
    const snapshot = event.snapshot || {}
    this._current.position = Math.max(0, Number(snapshot.position) || this._current.position || 0)
    this._current.duration = Math.max(0, Number(snapshot.duration) || this._current.duration || 0)
    if (event.type === 'stopped') {
      this.flush({ release: true }).catch(() => {})
      return
    }
    if (event.type === 'eof' || event.type === 'error') {
      this.flush().catch(() => {})
      return
    }
    if (['position', 'duration', 'paused'].includes(event.type)) this._schedule()
  }

  flush(options = {}) {
    this._cancelTimer()
    const write = this._current ? this._persistCurrent() : Promise.resolve(null)
    if (options.release) this._current = null
    return write
  }

  invalidate() {
    this._generation += 1
    this._cancelTimer()
    this._current = null
    this._lastWriteAt = 0
  }

  dispose() {
    const flushed = this.flush({ release: true }).catch(() => {})
    if (this._player && typeof this._player.off === 'function') this._player.off('event', this._onEvent)
    if (this._unsubscribeAuth) this._unsubscribeAuth()
    this._unsubscribeAuth = null
    return flushed
  }

  _capture(snapshot = {}) {
    const current = snapshot.current || {}
    const fileId = String(current.fileId || '')
    const mimeType = String(current.mimeType || '')
    const scope = accountScopeFromAccessToken(this._auth.accessToken)
    if (!scope || !fileId || !mimeType.toLowerCase().startsWith('video/')) return
    this._current = {
      generation: this._generation,
      accountScope: scope,
      authEpoch: Number(this._auth.authEpoch) || 0,
      fileId,
      name: String(current.title || '视频'),
      mimeType,
      position: Math.max(0, Number(snapshot.position) || 0),
      duration: Math.max(0, Number(snapshot.duration) || 0),
    }
    this._lastWriteAt = 0
  }

  _sessionMatches(current = this._current) {
    if (!current || current.generation !== this._generation) return false
    return current.authEpoch === (Number(this._auth.authEpoch) || 0) &&
      current.accountScope === accountScopeFromAccessToken(this._auth.accessToken)
  }

  _schedule() {
    if (this._timer || !this._sessionMatches()) return
    const elapsed = Math.max(0, this._now() - this._lastWriteAt)
    const delay = Math.max(0, this._writeIntervalMs - elapsed)
    if (delay === 0) {
      this._persistCurrent().catch(() => {})
      return
    }
    const generation = this._generation
    this._timer = this._setTimeout(() => {
      this._timer = null
      if (generation !== this._generation || !this._sessionMatches()) return
      this._persistCurrent().catch(() => {})
    }, delay)
  }

  _persistCurrent() {
    const current = this._current
    if (!this._sessionMatches(current)) return Promise.resolve(null)
    const now = this._now()
    this._lastWriteAt = now
    const record = {
      fileId: current.fileId,
      name: current.name,
      mimeType: current.mimeType,
      position: current.position,
      duration: current.duration,
      viewedAt: now,
    }
    return Promise.resolve(this._store.record(current.accountScope, record))
  }

  _cancelTimer() {
    if (this._timer) this._clearTimeout(this._timer)
    this._timer = null
  }
}

module.exports = { PlaybackHistoryObserver }
