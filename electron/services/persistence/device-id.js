'use strict'

const { randomBytes } = require('node:crypto')

// Generate a PikPak device id in the official format: "wdi10.<32 hex>".
// The API device id sent in requests is the 32-hex suffix (see auth-manager).
// Phase 3 persists this; Phase 1 generates a fresh one per process start.
function generateDeviceId() {
  return 'wdi10.' + randomBytes(16).toString('hex')
}

module.exports = { generateDeviceId }
