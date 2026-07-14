'use strict'

const test = require('node:test')
const assert = require('node:assert')
const { createHash } = require('node:crypto')
const {
  decodeTorrent,
  torrentToMagnet,
  MAX_TORRENT_BYTES,
} = require('../services/cloud/torrent-magnet')

function torrent(info) {
  return Buffer.concat([Buffer.from('d4:info'), info, Buffer.from('e')])
}

test('v1 Torrent hashes the exact original info byte slice', () => {
  const info = Buffer.from('d6:lengthi1e4:name4:test12:piece lengthi16384e6:pieces20:12345678901234567890e')
  const expected = createHash('sha1').update(info).digest('hex')
  assert.strictEqual(torrentToMagnet(torrent(info)), `magnet:?xt=urn:btih:${expected}`)
  assert.deepStrictEqual(decodeTorrent(torrent(info)).infoBytes, info)
})

test('hybrid Torrent prefers btih and v2-only Torrent produces btmh', () => {
  const hybrid = Buffer.from('d12:meta versioni2e4:name4:test6:pieces20:12345678901234567890e')
  assert.strictEqual(
    torrentToMagnet(torrent(hybrid)),
    `magnet:?xt=urn:btih:${createHash('sha1').update(hybrid).digest('hex')}`
  )

  const v2 = Buffer.from('d9:file treede12:meta versioni2e4:name4:teste')
  assert.strictEqual(
    torrentToMagnet(torrent(v2)),
    `magnet:?xt=urn:btmh:1220${createHash('sha256').update(v2).digest('hex')}`
  )
})

test('Torrent parser rejects malformed, trailing, deep, excessive and unsupported input', () => {
  assert.throws(() => torrentToMagnet(Buffer.from('not-bencode')), /unknown marker/)
  assert.throws(() => torrentToMagnet(Buffer.from('d4:infod4:name4:testeejunk')), /trailing/)
  assert.throws(() => torrentToMagnet(Buffer.from('d4:infod4:name4:testee')), error => error.code === 'torrent_unsupported')
  assert.throws(
    () => decodeTorrent(Buffer.from(`${'l'.repeat(66)}${'e'.repeat(66)}`), { maxDepth: 64 }),
    error => error.code === 'torrent_too_deep'
  )
  assert.throws(
    () => decodeTorrent(Buffer.from('li1ei2ee'), { maxNodes: 2 }),
    error => error.code === 'torrent_too_many_nodes'
  )
  assert.throws(
    () => decodeTorrent(Buffer.alloc(MAX_TORRENT_BYTES + 1)),
    error => error.code === 'torrent_too_large'
  )
})
