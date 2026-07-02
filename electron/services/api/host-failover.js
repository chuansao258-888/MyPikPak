'use strict'

// Port of src/api/HostFailover.cpp. Rotates a base host across backup domains
// (mypikpak.com -> .net -> pickpackapp.com), preserving the subdomain prefix.
// Used so a failing host can be retried against its sibling domains.

const { backupDomains } = require('./endpoint-config')

class HostFailover {
  constructor(baseHost) {
    const domains = backupDomains()
    // Find which backup domain the base host ends with, keep the leading
    // subdomain prefix (including the '.'), and seed rotation at that index.
    for (let i = 0; i < domains.length; i++) {
      const domain = domains[i]
      if (baseHost === domain) {
        this._prefix = ''
        this._index = i
        return
      }
      if (baseHost.endsWith(domain)) {
        // The char before the matched domain must be a label separator so
        // "notmypikpak.com" doesn't match "mypikpak.com".
        const prefixLen = baseHost.length - domain.length
        if (prefixLen > 0 && baseHost[prefixLen - 1] === '.') {
          this._prefix = baseHost.slice(0, prefixLen) // includes trailing '.'
          this._index = i
          return
        }
      }
    }
    // No backup domain matched: start exhausted so nextUrl() returns empty.
    this._prefix = baseHost
    this._index = domains.length
  }

  nextUrl(path) {
    const domains = backupDomains()
    if (this._index >= domains.length) return ''
    const host = this._prefix + domains[this._index]
    this._index++
    return `https://${host}${path}`
  }

  exhausted() {
    return this._index >= backupDomains().length
  }
}

module.exports = { HostFailover }
