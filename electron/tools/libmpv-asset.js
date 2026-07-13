#!/usr/bin/env node
'use strict'

const crypto = require('node:crypto')
const fs = require('node:fs')
const path = require('node:path')
const { spawnSync } = require('node:child_process')
const { pipeline } = require('node:stream/promises')
const { Readable } = require('node:stream')

const electronRoot = path.resolve(__dirname, '..')
const repositoryRoot = path.resolve(electronRoot, '..')

const CONTRACT = Object.freeze({
  assetName: 'mpv-dev-x86_64-20260607-git-71ebd08.7z',
  assetUrl: 'https://github.com/shinchiro/mpv-winbuild-cmake/releases/download/20260607/mpv-dev-x86_64-20260607-git-71ebd08.7z',
  archiveSha256: 'faa0be46643cd889a1d816696f60b9962d7bb70e9d9d6e619da368d0b22211d6',
  dllSha256: '02fa97cbdb32a651addbb0eafcdc8446e3b4cb7a09da83518dac4fbf8d62fd81',
  requiredFiles: Object.freeze([
    'include/mpv/client.h',
    'include/mpv/render.h',
    'include/mpv/render_gl.h',
    'include/mpv/stream_cb.h',
    'libmpv-2.dll',
    'libmpv.dll.a',
  ]),
  noticeSha256: Object.freeze({
    Copyright: 'bfe9ee4cceabcb8ecbfadf208d04156f73d801e6a57369a5606bb8341e204a23',
    'LICENSE.GPL': 'edaef632cbb643e4e7a221717a6c441a4c1a7c918e6e4d56debc3d8739b233f6',
    'LICENSE.LGPL': '72b672113d642cbb8ef5dcc76938db801983c56e50b1400ab930f1a64d6dc8d9',
  }),
})

function sha256(file) {
  return crypto.createHash('sha256').update(fs.readFileSync(file)).digest('hex')
}

function listFiles(root, current = root) {
  if (!fs.existsSync(current)) return []
  const files = []
  for (const entry of fs.readdirSync(current, { withFileTypes: true })) {
    const fullPath = path.join(current, entry.name)
    if (entry.isDirectory()) files.push(...listFiles(root, fullPath))
    else if (entry.isFile()) files.push(path.relative(root, fullPath).split(path.sep).join('/'))
  }
  return files.sort()
}

function validateExtracted(targetDir, contract = CONTRACT) {
  for (const relative of contract.requiredFiles) {
    if (!fs.existsSync(path.join(targetDir, ...relative.split('/')))) {
      throw new Error(`missing required file: ${relative}`)
    }
  }
  const expected = [...contract.requiredFiles].sort()
  const actual = listFiles(targetDir)
  const unexpected = actual.find((file) => !expected.includes(file))
  if (unexpected) throw new Error(`unexpected file in libmpv asset: ${unexpected}`)
  const missing = expected.find((file) => !actual.includes(file))
  if (missing) throw new Error(`missing required file: ${missing}`)
  const dllHash = sha256(path.join(targetDir, 'libmpv-2.dll'))
  if (dllHash !== contract.dllSha256) {
    throw new Error(`DLL SHA-256 mismatch: expected ${contract.dllSha256}, got ${dllHash}`)
  }
  return { dllSha256: dllHash, files: actual }
}

function extractWithTar(archive, targetDir) {
  const result = spawnSync('tar', ['-xf', archive, '-C', targetDir], { encoding: 'utf8' })
  if (result.error) throw new Error(`failed to start tar: ${result.error.message}`)
  if (result.status !== 0) throw new Error(`tar extraction failed: ${(result.stderr || '').trim() || `exit ${result.status}`}`)
}

async function downloadArchive(url, partial, fetchImpl) {
  fs.rmSync(partial, { force: true })
  try {
    const response = await fetchImpl(url, { redirect: 'follow' })
    if (!response.ok || !response.body) throw new Error(`asset download failed: HTTP ${response.status}`)
    await pipeline(Readable.fromWeb(response.body), fs.createWriteStream(partial, { flags: 'wx' }))
  } catch (error) {
    fs.rmSync(partial, { force: true })
    throw error
  }
}

async function fetchAsset(options = {}) {
  const contract = options.contract || CONTRACT
  const cacheDir = options.cacheDir || path.join(electronRoot, '.cache', 'mpv')
  const targetDir = options.targetDir || path.join(repositoryRoot, 'third_party', 'mpv')
  const fetchImpl = options.fetchImpl || globalThis.fetch
  const extractArchive = options.extractArchive || extractWithTar
  if (typeof fetchImpl !== 'function') throw new Error('Node.js fetch is unavailable')

  fs.mkdirSync(cacheDir, { recursive: true })
  const archive = path.join(cacheDir, contract.assetName)
  const partial = `${archive}.partial`
  if (fs.existsSync(archive)) {
    const actual = sha256(archive)
    if (actual !== contract.archiveSha256) {
      throw new Error(`cached archive SHA-256 mismatch: expected ${contract.archiveSha256}, got ${actual}`)
    }
  } else {
    await downloadArchive(contract.assetUrl, partial, fetchImpl)
    const actual = sha256(partial)
    if (actual !== contract.archiveSha256) {
      fs.rmSync(partial, { force: true })
      throw new Error(`archive SHA-256 mismatch: expected ${contract.archiveSha256}, got ${actual}`)
    }
    fs.renameSync(partial, archive)
  }

  try {
    validateExtracted(targetDir, contract)
    return { archive, targetDir, reused: true }
  } catch {
    // A valid archive remains authoritative; replace only after staging validates.
  }

  const staging = `${targetDir}.partial-${process.pid}`
  fs.rmSync(staging, { recursive: true, force: true })
  fs.mkdirSync(staging, { recursive: true })
  try {
    await extractArchive(archive, staging)
    validateExtracted(staging, contract)
    fs.rmSync(targetDir, { recursive: true, force: true })
    fs.mkdirSync(path.dirname(targetDir), { recursive: true })
    fs.renameSync(staging, targetDir)
  } catch (error) {
    fs.rmSync(staging, { recursive: true, force: true })
    throw error
  }
  return { archive, targetDir, reused: false }
}

function validatePackage(options = {}) {
  const contract = options.contract || CONTRACT
  const targetDir = options.targetDir || path.join(repositoryRoot, 'third_party', 'mpv')
  const addon = options.addon || path.join(electronRoot, 'native', 'mpv-addon', 'build', 'Release', 'mpv-addon.node')
  const notices = options.notices || path.join(electronRoot, 'third_party_notices', 'mpv')
  const packageFile = options.packageFile || path.join(electronRoot, 'package.json')
  const projectLicense = options.projectLicense || path.join(repositoryRoot, 'LICENSE')
  validateExtracted(targetDir, contract)
  if (!fs.existsSync(addon)) throw new Error('mpv native addon is not built')
  if (!fs.existsSync(projectLicense)) throw new Error('root project LICENSE is missing')
  const packageMetadata = JSON.parse(fs.readFileSync(packageFile, 'utf8'))
  if (packageMetadata.license !== 'GPL-2.0-or-later') throw new Error('package license must be GPL-2.0-or-later')
  if (!fs.readFileSync(projectLicense, 'utf8').includes('GNU GENERAL PUBLIC LICENSE')) {
    throw new Error('root project LICENSE is not the expected GPL text')
  }
  for (const [name, expected] of Object.entries(contract.noticeSha256)) {
    const file = path.join(notices, name)
    if (!fs.existsSync(file)) throw new Error(`required mpv notice is missing: ${name}`)
    const actual = sha256(file)
    if (actual !== expected) throw new Error(`mpv notice SHA-256 mismatch: ${name}`)
  }
  const sourceFile = path.join(notices, 'SOURCE.txt')
  if (!fs.existsSync(sourceFile)) throw new Error('required mpv notice is missing: SOURCE.txt')
  const source = fs.readFileSync(sourceFile, 'utf8').toLowerCase()
  for (const value of [contract.assetUrl, contract.archiveSha256, contract.dllSha256]) {
    if (!source.includes(value.toLowerCase())) throw new Error(`SOURCE.txt does not record: ${value}`)
  }
  return { addon, dllSha256: contract.dllSha256 }
}

async function main() {
  const command = process.argv[2]
  if (command === 'fetch') {
    const result = await fetchAsset()
    console.log(`LIBMPV_ASSET:${result.reused ? 'reused' : 'installed'}:${CONTRACT.dllSha256}`)
  } else if (command === 'verify') {
    const result = validateExtracted(path.join(repositoryRoot, 'third_party', 'mpv'))
    console.log(`LIBMPV_ASSET:verified:${result.dllSha256}`)
  } else if (command === 'verify-package') {
    const result = validatePackage()
    console.log(`LIBMPV_PACKAGE:verified:${result.dllSha256}`)
  } else {
    throw new Error(`unknown command: ${command || '(missing)'}`)
  }
}

if (require.main === module) {
  main().catch((error) => {
    console.error(`LIBMPV_ASSET_ERROR:${error.message}`)
    process.exitCode = 1
  })
}

module.exports = {
  CONTRACT,
  fetchAsset,
  sha256,
  validateExtracted,
  validatePackage,
}
