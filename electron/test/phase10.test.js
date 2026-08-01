const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const test = require('node:test')

test('non-media open path falls back to download while media keeps viewer route', () => {
  const bridge = fs.readFileSync(path.join(__dirname, '..', 'renderer', 'bridge.js'), 'utf8')
  assert.match(bridge, /if \(isImage\(file\) \|\| isVideo\(file\)\)[\s\S]*openMediaWindow\(file\)[\s\S]*queueDownload\(file\)/)
})

test('drag upload uses preload path extraction and Main IPC boundary', () => {
  const preload = fs.readFileSync(path.join(__dirname, '..', 'preload', 'index.js'), 'utf8')
  assert.match(preload, /webUtils\.getPathForFile/)
  assert.match(preload, /pikpak:queue-dropped-upload/)
  assert.doesNotMatch(preload, /contextBridge[\s\S]*expose.*getPathForFile/)
})

test('phase10 keeps local paths out of renderer source and DTO contracts', () => {
  const bridge = fs.readFileSync(path.join(__dirname, '..', 'renderer', 'bridge.js'), 'utf8')
  assert.doesNotMatch(bridge, /destPath|sourcePath|stagingPath/)
})

test('upload name policy supports keep-both, skip, and cancel', () => {
  const { chooseRemoteName } = require('../services/transfers/upload-name-policy')
  assert.equal(chooseRemoteName('a.txt', ['a.txt'], 'keepBoth').remoteName, 'a (1).txt')
  assert.equal(chooseRemoteName('a.txt', ['a.txt'], 'skip').action, 'skip')
  assert.throws(() => chooseRemoteName('a.txt', ['a.txt'], 'cancel'), /conflict/)
})

test('phase10 wiring includes visible drop hint and detail/archive routes', () => {
  const html = fs.readFileSync(path.join(__dirname, '..', 'renderer', 'index.html'), 'utf8')
  const bridge = fs.readFileSync(path.join(__dirname, '..', 'renderer', 'bridge.js'), 'utf8')
  assert.match(html, /drop-active::after/)
  assert.match(bridge, /phase10\.dropHint/)
  assert.match(bridge, /getFileDetail/)
  assert.match(bridge, /decompress(?:File|List)/)
})

test('dropped upload asserts sender liveness before discovery', () => {
  const source = fs.readFileSync(path.join(__dirname, '..', 'services', 'transfers', 'upload-selection-coordinator.js'), 'utf8')
  assert.match(source, /async queuePaths[\s\S]*this\._assertActive\(expectedAuthEpoch, sender\)/)
})
