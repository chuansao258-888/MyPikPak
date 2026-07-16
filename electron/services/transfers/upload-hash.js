'use strict'

const crypto = require('node:crypto')
const fs = require('node:fs')

const GCID_BLOCK_SIZE = 256 * 1024

function calculateUploadHashes(filePath) {
  const stat = fs.statSync(filePath)
  const total = stat.size
  const payload = crypto.createHash('sha256')
  const gcid = crypto.createHash('sha1')
  const fd = fs.openSync(filePath, 'r')
  try {
    const buffer = Buffer.allocUnsafe(GCID_BLOCK_SIZE)
    let offset = 0
    while (offset < total) {
      const read = fs.readSync(fd, buffer, 0, Math.min(GCID_BLOCK_SIZE, total - offset), offset)
      if (read <= 0) break
      const chunk = buffer.subarray(0, read)
      payload.update(chunk)
      if (total <= GCID_BLOCK_SIZE) gcid.update(chunk)
      else gcid.update(crypto.createHash('sha1').update(chunk).digest())
      offset += read
    }
  } finally {
    fs.closeSync(fd)
  }
  return { hash: gcid.digest('hex'), payloadSha256: payload.digest('hex') }
}

module.exports = { GCID_BLOCK_SIZE, calculateUploadHashes }
