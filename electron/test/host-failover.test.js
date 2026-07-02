const test = require('node:test')
const assert = require('node:assert')
const { HostFailover } = require('../services/api/host-failover')

// Ported from tests/test_host_failover.cpp (the HostFailover cases; the
// DownloadJob resume cases belong to Phase 3 transfers).

test('rotation order across all three backup domains', () => {
  const f = new HostFailover('user.mypikpak.com')
  assert.strictEqual(f.nextUrl('/v1/auth/token'), 'https://user.mypikpak.com/v1/auth/token')
  assert.strictEqual(f.nextUrl('/v1/auth/token'), 'https://user.mypikpak.net/v1/auth/token')
  assert.strictEqual(f.nextUrl('/v1/auth/token'), 'https://user.pickpackapp.com/v1/auth/token')
  assert.ok(f.exhausted())
  assert.strictEqual(f.nextUrl('/v1/auth/token'), '')
  assert.ok(f.exhausted())
})

test('starts mid-rotation when base host is a .net backup', () => {
  const f = new HostFailover('api-drive.mypikpak.net')
  assert.strictEqual(f.nextUrl('/list'), 'https://api-drive.mypikpak.net/list')
  assert.strictEqual(f.nextUrl('/list'), 'https://api-drive.pickpackapp.com/list')
  assert.ok(f.exhausted())
})

test('drive host rotates with its subdomain prefix', () => {
  const f = new HostFailover('api-drive.mypikpak.com')
  assert.strictEqual(f.nextUrl('/files'), 'https://api-drive.mypikpak.com/files')
  assert.strictEqual(f.nextUrl('/files'), 'https://api-drive.mypikpak.net/files')
  assert.ok(!f.exhausted())
})

test('non-matching base host starts exhausted', () => {
  const f = new HostFailover('example.com')
  assert.ok(f.exhausted())
  assert.strictEqual(f.nextUrl('/x'), '')
})

test('does not false-match a host whose suffix merely contains a backup domain', () => {
  // "notmypikpak.com" ends with "mypikpak.com" but the preceding char is a
  // letter, not '.', so it must not match (mirrors the C++ guard).
  const f = new HostFailover('notmypikpak.com')
  assert.ok(f.exhausted())
})
