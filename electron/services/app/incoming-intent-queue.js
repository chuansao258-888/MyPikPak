'use strict'

const { URL } = require('node:url')

function normalizeMagnet(value) {
  const text = String(value || '').trim()
  if (!/^magnet:\?xt=urn:(?:btih|btmh):[A-Za-z0-9]+(?:[&#].*)?$/i.test(text)) return ''
  return text
}

class IncomingIntentQueue {
  constructor(limit = 32) { this._limit = Math.max(1, Math.trunc(limit)); this._items = []; this._seen = new Set() }
  add(value) {
    const magnet = normalizeMagnet(value)
    if (!magnet || this._seen.has(magnet)) return false
    this._seen.add(magnet); this._items.push(magnet)
    if (this._items.length > this._limit) this._seen.delete(this._items.shift())
    return true
  }
  drain() { const out = this._items.slice(); this._items = []; this._seen.clear(); return out }
  get size() { return this._items.length }
}

function magnetFromArgv(argv) {
  for (const raw of Array.isArray(argv) ? argv : []) {
    const text = String(raw || '')
    if (/^magnet:/i.test(text)) return normalizeMagnet(text)
    if (/\.torrent$/i.test(text)) return text
  }
  return ''
}

module.exports = { IncomingIntentQueue, normalizeMagnet, magnetFromArgv }
