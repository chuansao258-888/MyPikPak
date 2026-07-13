const test = require('node:test')
const assert = require('node:assert/strict')
const {
  nextGalleryIndex,
  endPlaybackAction,
  shouldHideVideoChrome,
} = require('../renderer/media-viewer')

test('gallery navigation wraps in both directions', () => {
  assert.strictEqual(nextGalleryIndex(0, 3, -1), 2)
  assert.strictEqual(nextGalleryIndex(2, 3, 1), 0)
  assert.strictEqual(nextGalleryIndex(0, 1, 1), 0)
  assert.strictEqual(nextGalleryIndex(0, 0, 1), 0)
})

test('playback-end policy has one deterministic action owner', () => {
  assert.deepStrictEqual(endPlaybackAction('list', 2, 3), { type: 'switch', index: 0 })
  assert.deepStrictEqual(endPlaybackAction('list', 0, 1), { type: 'switch', index: 0 })
  assert.deepStrictEqual(endPlaybackAction('single', 1, 3), { type: 'restart' })
  assert.deepStrictEqual(endPlaybackAction('pause', 1, 3), { type: 'pause' })
})

test('video chrome hides only during uninterrupted playback', () => {
  const playing = { mediaType: 'video', paused: false, buffering: false, seeking: false, settingsOpen: false }
  assert.strictEqual(shouldHideVideoChrome(playing), true)
  for (const key of ['paused', 'buffering', 'seeking', 'settingsOpen', 'controlsFocused']) {
    assert.strictEqual(shouldHideVideoChrome({ ...playing, [key]: true }), false, key)
  }
  assert.strictEqual(shouldHideVideoChrome({ ...playing, mediaType: 'image' }), false)
})
