'use strict'

const { createHash } = require('node:crypto')

const MAX_TORRENT_BYTES = 4 * 1024 * 1024
const MAX_DEPTH = 64
const MAX_NODES = 100000

function torrentError(message, code = 'torrent_invalid') {
  const error = new Error(message)
  error.code = code
  return error
}

function decodeTorrent(buffer, limits = {}) {
  if (!Buffer.isBuffer(buffer)) throw torrentError('torrent content must be bytes')
  const maxBytes = Number(limits.maxBytes || MAX_TORRENT_BYTES)
  const maxDepth = Number(limits.maxDepth || MAX_DEPTH)
  const maxNodes = Number(limits.maxNodes || MAX_NODES)
  if (buffer.length === 0) throw torrentError('torrent file is empty')
  if (buffer.length > maxBytes) throw torrentError('torrent file exceeds 4 MiB', 'torrent_too_large')

  let offset = 0
  let nodes = 0

  const readValue = (depth) => {
    if (depth > maxDepth) throw torrentError('torrent nesting is too deep', 'torrent_too_deep')
    nodes += 1
    if (nodes > maxNodes) throw torrentError('torrent has too many values', 'torrent_too_many_nodes')
    if (offset >= buffer.length) throw torrentError('torrent value is truncated')
    const marker = buffer[offset]

    if (marker >= 0x30 && marker <= 0x39) {
      const lengthStart = offset
      while (offset < buffer.length && buffer[offset] >= 0x30 && buffer[offset] <= 0x39) offset += 1
      if (offset >= buffer.length || buffer[offset] !== 0x3a) throw torrentError('torrent string length is malformed')
      const lengthText = buffer.subarray(lengthStart, offset).toString('ascii')
      if (lengthText.length > 1 && lengthText[0] === '0') throw torrentError('torrent string length has a leading zero')
      const length = Number(lengthText)
      if (!Number.isSafeInteger(length)) throw torrentError('torrent string length is invalid')
      offset += 1
      const end = offset + length
      if (end > buffer.length) throw torrentError('torrent string is truncated')
      const value = buffer.subarray(offset, end)
      offset = end
      return value
    }

    if (marker === 0x69) {
      offset += 1
      const start = offset
      while (offset < buffer.length && buffer[offset] !== 0x65) offset += 1
      if (offset >= buffer.length) throw torrentError('torrent integer is truncated')
      const text = buffer.subarray(start, offset).toString('ascii')
      if (!/^(?:0|-?[1-9]\d*)$/.test(text) || text === '-0') throw torrentError('torrent integer is malformed')
      const value = Number(text)
      if (!Number.isSafeInteger(value)) throw torrentError('torrent integer exceeds safe range')
      offset += 1
      return value
    }

    if (marker === 0x6c) {
      offset += 1
      const value = []
      while (offset < buffer.length && buffer[offset] !== 0x65) value.push(readValue(depth + 1))
      if (offset >= buffer.length) throw torrentError('torrent list is truncated')
      offset += 1
      return value
    }

    if (marker === 0x64) {
      offset += 1
      const value = new Map()
      while (offset < buffer.length && buffer[offset] !== 0x65) {
        const keyBytes = readValue(depth + 1)
        if (!Buffer.isBuffer(keyBytes)) throw torrentError('torrent dictionary key is not a string')
        const key = keyBytes.toString('utf8')
        if (value.has(key)) throw torrentError('torrent dictionary contains a duplicate key')
        const valueStart = offset
        const child = readValue(depth + 1)
        value.set(key, { value: child, start: valueStart, end: offset })
      }
      if (offset >= buffer.length) throw torrentError('torrent dictionary is truncated')
      offset += 1
      return value
    }

    throw torrentError('torrent value has an unknown marker')
  }

  const root = readValue(0)
  if (offset !== buffer.length) throw torrentError('torrent file has trailing data')
  if (!(root instanceof Map)) throw torrentError('torrent root is not a dictionary')
  const info = root.get('info')
  if (!info || !(info.value instanceof Map)) throw torrentError('torrent info dictionary is missing')
  return { info: info.value, infoBytes: buffer.subarray(info.start, info.end) }
}

function torrentToMagnet(buffer, limits = {}) {
  const decoded = decodeTorrent(buffer, limits)
  const isV1OrHybrid = decoded.info.has('pieces')
  if (isV1OrHybrid) {
    const digest = createHash('sha1').update(decoded.infoBytes).digest('hex')
    return `magnet:?xt=urn:btih:${digest}`
  }
  const metaVersion = decoded.info.get('meta version')
  if (metaVersion && metaVersion.value === 2) {
    const digest = createHash('sha256').update(decoded.infoBytes).digest('hex')
    return `magnet:?xt=urn:btmh:1220${digest}`
  }
  throw torrentError('torrent metadata version is unsupported', 'torrent_unsupported')
}

module.exports = {
  MAX_TORRENT_BYTES,
  MAX_DEPTH,
  MAX_NODES,
  decodeTorrent,
  torrentToMagnet,
}
