'use strict'

const fs = require('node:fs')
const path = require('node:path')
const { appDataRoot } = require('./app-data')

function electronSafeStorageCodec() {
  try {
    const electron = require('electron')
    const safeStorage = electron && electron.safeStorage
    if (safeStorage &&
        typeof safeStorage.encryptString === 'function' &&
        typeof safeStorage.decryptString === 'function' &&
        (!safeStorage.isEncryptionAvailable || safeStorage.isEncryptionAvailable())) {
      return {
        encrypt: (plain) => safeStorage.encryptString(plain).toString('base64'),
        decrypt: (cipher) => safeStorage.decryptString(Buffer.from(cipher, 'base64')),
      }
    }
  } catch {
    /* plain node tests */
  }
  return null
}

class TokenStore {
  constructor(filePath, codec) {
    this._filePath = filePath || path.join(appDataRoot(), 'tokens.json')
    this._codec = codec || electronSafeStorageCodec()
  }

  load() {
    if (!this._codec) return null
    let doc
    try {
      doc = JSON.parse(fs.readFileSync(this._filePath, 'utf8'))
    } catch {
      return null
    }
    if (!doc || typeof doc !== 'object' || !doc.t) return null
    try {
      const parts = this._codec.decrypt(doc.t).split('\n')
      if (parts.length < 4) return null
      const set = {
        access: parts[0],
        refresh: parts[1],
        accessExpiresAt: Number(parts[2]) || 0,
        refreshExpiresAt: Number(parts[3]) || 0,
      }
      return set.access && set.refresh ? set : null
    } catch {
      return null
    }
  }

  save(set) {
    if (!this._codec) throw new Error('token encryption is not available')
    const joined = [
      set.access || '',
      set.refresh || '',
      String(set.accessExpiresAt || 0),
      String(set.refreshExpiresAt || 0),
    ].join('\n')
    fs.mkdirSync(path.dirname(this._filePath), { recursive: true })
    fs.writeFileSync(this._filePath, JSON.stringify({ t: this._codec.encrypt(joined) }, null, 2), 'utf8')
  }

  clear() {
    try {
      fs.unlinkSync(this._filePath)
    } catch (error) {
      if (!error || error.code !== 'ENOENT') throw error
    }
  }
}

module.exports = { TokenStore, electronSafeStorageCodec }
