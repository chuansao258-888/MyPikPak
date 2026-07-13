const test = require('node:test')
const assert = require('node:assert')
const fs = require('node:fs')
const os = require('node:os')
const path = require('node:path')
const { TokenStore } = require('../services/persistence/token-store')

function tempFile(name) {
  return path.join(fs.mkdtempSync(path.join(os.tmpdir(), 'pikpak-token-')), name)
}

function testCodec() {
  return {
    encrypt: (plain) => Buffer.from(`wrapped:${plain}`, 'utf8').toString('base64'),
    decrypt: (cipher) => {
      const raw = Buffer.from(cipher, 'base64').toString('utf8')
      if (!raw.startsWith('wrapped:')) throw new Error('bad wrapper')
      return raw.slice('wrapped:'.length)
    },
  }
}

test('TokenStore round-trips an encrypted token set', () => {
  const file = tempFile('tokens.json')
  const store = new TokenStore(file, testCodec())
  store.save({ access: 'acc123', refresh: 'ref456', accessExpiresAt: 1000, refreshExpiresAt: 2000 })
  assert.deepStrictEqual(new TokenStore(file, testCodec()).load(), {
    access: 'acc123',
    refresh: 'ref456',
    accessExpiresAt: 1000,
    refreshExpiresAt: 2000,
  })
  const raw = fs.readFileSync(file, 'utf8')
  assert.doesNotMatch(raw, /acc123|ref456/)
})

test('TokenStore returns null when absent and clear removes persisted tokens', () => {
  const file = tempFile('tokens.json')
  const store = new TokenStore(file, testCodec())
  assert.strictEqual(store.load(), null)
  store.save({ access: 'a', refresh: 'r', accessExpiresAt: 1, refreshExpiresAt: 2 })
  store.clear()
  assert.strictEqual(store.load(), null)
})

test('TokenStore without encryption availability is empty and refuses save', () => {
  const store = new TokenStore(tempFile('tokens.json'), null)
  assert.strictEqual(store.load(), null)
  assert.throws(() => store.save({ access: 'a', refresh: 'r' }), /token encryption is not available/)
})

test('TokenStore clear ignores only an absent file and surfaces other deletion failures', () => {
  const store = new TokenStore(tempFile('tokens.json'), testCodec())
  assert.doesNotThrow(() => store.clear())

  const unlinkSync = fs.unlinkSync
  fs.unlinkSync = () => {
    const error = new Error('permission denied')
    error.code = 'EACCES'
    throw error
  }
  try {
    assert.throws(() => store.clear(), error => error.code === 'EACCES')
  } finally {
    fs.unlinkSync = unlinkSync
  }
})
