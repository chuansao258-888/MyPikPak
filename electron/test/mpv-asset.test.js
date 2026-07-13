'use strict'

const test = require('node:test')
const assert = require('node:assert/strict')
const crypto = require('node:crypto')
const fs = require('node:fs')
const os = require('node:os')
const path = require('node:path')
const {
  CONTRACT,
  fetchAsset,
  validateExtracted,
} = require('../tools/libmpv-asset')

function digest(value) {
  return crypto.createHash('sha256').update(value).digest('hex')
}

function fixture(t) {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'pikpak-mpv-asset-'))
  t.after(() => fs.rmSync(root, { recursive: true, force: true }))
  return {
    cacheDir: path.join(root, 'cache'),
    targetDir: path.join(root, 'target'),
  }
}

function testContract(archive = 'archive', dll = 'dll') {
  return {
    ...CONTRACT,
    assetUrl: 'https://example.invalid/libmpv.7z',
    archiveSha256: digest(archive),
    dllSha256: digest(dll),
  }
}

function writeExtracted(root, contract, dll = 'dll') {
  for (const relative of contract.requiredFiles) {
    const file = path.join(root, ...relative.split('/'))
    fs.mkdirSync(path.dirname(file), { recursive: true })
    fs.writeFileSync(file, relative === 'libmpv-2.dll' ? dll : relative)
  }
}

test('byte-hashed mpv notices keep canonical LF bytes in Windows worktrees', () => {
  const repositoryRoot = path.resolve(__dirname, '..', '..')
  const attributes = fs.readFileSync(path.join(repositoryRoot, '.gitattributes'), 'utf8')
  assert.match(
    attributes,
    /^\/electron\/third_party_notices\/mpv\/\*\s+text\s+eol=lf$/m
  )
  for (const [name, expected] of Object.entries(CONTRACT.noticeSha256)) {
    const file = path.join(__dirname, '..', 'third_party_notices', 'mpv', name)
    assert.equal(digest(fs.readFileSync(file)), expected, name)
  }
})

test('fixed libmpv contract pins the release asset and both hashes', () => {
  assert.equal(CONTRACT.assetName, 'mpv-dev-x86_64-20260607-git-71ebd08.7z')
  assert.equal(CONTRACT.archiveSha256, 'faa0be46643cd889a1d816696f60b9962d7bb70e9d9d6e619da368d0b22211d6')
  assert.equal(CONTRACT.dllSha256, '02fa97cbdb32a651addbb0eafcdc8446e3b4cb7a09da83518dac4fbf8d62fd81')
  assert.match(CONTRACT.assetUrl, /\/releases\/download\/20260607\//)
})

test('extracted asset requires the exact file list and DLL hash', (t) => {
  const { targetDir } = fixture(t)
  const contract = testContract()
  writeExtracted(targetDir, contract)
  assert.doesNotThrow(() => validateExtracted(targetDir, contract))

  fs.writeFileSync(path.join(targetDir, 'unexpected.txt'), 'unexpected')
  assert.throws(() => validateExtracted(targetDir, contract), /unexpected file/)
  fs.rmSync(path.join(targetDir, 'unexpected.txt'))

  fs.writeFileSync(path.join(targetDir, 'libmpv-2.dll'), 'tampered')
  assert.throws(() => validateExtracted(targetDir, contract), /DLL SHA-256 mismatch/)
  fs.rmSync(path.join(targetDir, 'include', 'mpv', 'client.h'))
  assert.throws(() => validateExtracted(targetDir, contract), /missing required file/)
})

test('fetch installs a verified archive through a staging directory', async (t) => {
  const paths = fixture(t)
  const contract = testContract()
  const result = await fetchAsset({
    ...paths,
    contract,
    fetchImpl: async () => new Response('archive', { status: 200 }),
    extractArchive: async (_archive, target) => writeExtracted(target, contract),
  })
  assert.equal(result.reused, false)
  assert.equal(fs.existsSync(path.join(paths.targetDir, 'libmpv-2.dll')), true)
  assert.doesNotThrow(() => validateExtracted(paths.targetDir, contract))
})

test('fetch rejects a corrupt cache without downloading a replacement', async (t) => {
  const paths = fixture(t)
  const contract = testContract()
  fs.mkdirSync(paths.cacheDir, { recursive: true })
  fs.writeFileSync(path.join(paths.cacheDir, contract.assetName), 'corrupt')
  let called = false
  await assert.rejects(fetchAsset({
    ...paths,
    contract,
    fetchImpl: async () => {
      called = true
      return new Response('archive', { status: 200 })
    },
  }), /cached archive SHA-256 mismatch/)
  assert.equal(called, false)
})

test('failed downloads remove partial files and do not replace the target', async (t) => {
  const paths = fixture(t)
  const contract = testContract('expected archive')
  writeExtracted(paths.targetDir, contract)
  await assert.rejects(fetchAsset({
    ...paths,
    contract,
    fetchImpl: async () => new Response('wrong archive', { status: 200 }),
  }), /archive SHA-256 mismatch/)
  assert.equal(fs.existsSync(path.join(paths.cacheDir, `${contract.assetName}.partial`)), false)
  assert.doesNotThrow(() => validateExtracted(paths.targetDir, contract))
})
