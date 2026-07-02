const test = require('node:test')
const assert = require('node:assert')
const ec = require('../services/api/endpoint-config')

// Ported from tests/test_endpoint_config.cpp.

test('primary hosts', () => {
  assert.strictEqual(ec.userHost(), 'user.mypikpak.com')
  assert.strictEqual(ec.driveHost(), 'api-drive.mypikpak.com')
})

test('backup domain order', () => {
  assert.deepStrictEqual(ec.backupDomains(), [
    'mypikpak.com',
    'mypikpak.net',
    'pickpackapp.com',
  ])
})

test('pinned IPs match config', () => {
  assert.deepStrictEqual(ec.pinnedIps('api-drive.mypikpak.com'), [
    '43.160.168.77',
    '43.160.172.63',
  ])
})

test('unknown host has no pinned IPs', () => {
  assert.deepStrictEqual(ec.pinnedIps('unknown.example.com'), [])
})
