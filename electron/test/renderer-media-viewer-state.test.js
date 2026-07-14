const test = require('node:test')
const assert = require('node:assert/strict')
const {
  nextGalleryIndex,
  endPlaybackAction,
  shouldHideVideoChrome,
  nextFullscreenFilmstripState,
  createImageResourceCache,
  createIdleVisibilityController,
  cloudSubtitleEntryType,
  mergeCloudPickerPage,
} = require('../renderer/media-viewer')

test('preview counter idle controller owns one timer, respects focus, and disposes cleanly', () => {
  const timers = new Map()
  const cleared = []
  const visibility = []
  let nextTimer = 0
  let focused = false
  const controller = createIdleVisibilityController({
    delay: 3000,
    setTimer(callback, delay) {
      const id = ++nextTimer
      timers.set(id, {
        callback() {
          timers.delete(id)
          callback()
        },
        delay,
      })
      return id
    },
    clearTimer(id) {
      cleared.push(id)
      timers.delete(id)
    },
    shouldKeepVisible: () => focused,
    onVisibilityChange: (visible) => visibility.push(visible),
  })

  controller.show()
  assert.deepStrictEqual(visibility, [true])
  assert.strictEqual(timers.get(1).delay, 3000)
  controller.schedule()
  assert.deepStrictEqual(cleared, [1])
  assert.strictEqual(timers.size, 1)

  focused = true
  timers.get(2).callback()
  assert.deepStrictEqual(visibility, [true], 'focused counter must remain visible')
  assert.strictEqual(controller.hasTimer(), false)

  focused = false
  controller.show()
  timers.get(3).callback()
  assert.deepStrictEqual(visibility, [true, true, false])

  controller.show()
  controller.dispose()
  assert.strictEqual(controller.hasTimer(), false)
  assert.ok(cleared.includes(4))
  controller.show()
  assert.strictEqual(timers.size, 0, 'disposed controller must not schedule another timer')
})

test('image resources are reused, bounded, disposed, and retried after failure', async () => {
  const loads = []
  const disposed = []
  let failOnce = true
  const cache = createImageResourceCache({
    limit: 2,
    load: async (fileId) => {
      loads.push(fileId)
      if (fileId === 'retry' && failOnce) {
        failOnce = false
        throw new Error('temporary image failure')
      }
      return { fileId }
    },
    dispose: (resource) => disposed.push(resource.fileId),
  })

  assert.strictEqual(await cache.load('a'), await cache.load('a'))
  assert.deepStrictEqual(loads, ['a'])
  await cache.load('b')
  await cache.load('c')
  cache.prune(['b', 'c'])
  await Promise.resolve()
  assert.strictEqual(cache.has('a'), false)
  assert.deepStrictEqual(disposed, ['a'])
  assert.strictEqual(cache.size(), 2)

  await assert.rejects(cache.load('retry'), /temporary image failure/)
  assert.strictEqual(cache.has('retry'), false)
  assert.deepStrictEqual(await cache.load('retry'), { fileId: 'retry' })
  assert.deepStrictEqual(loads.filter((id) => id === 'retry'), ['retry', 'retry'])

  cache.clear()
  await Promise.resolve()
  assert.strictEqual(cache.size(), 0)
  assert.ok(disposed.includes('b'))
  assert.ok(disposed.includes('c'))
  assert.ok(disposed.includes('retry'))
})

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

test('fullscreen filmstrip state collapses transactionally and restores the prior choice', () => {
  const enteredOpen = nextFullscreenFilmstripState({ open: true, restoreOpen: null }, true)
  assert.deepStrictEqual(enteredOpen, { open: false, restoreOpen: true })
  assert.deepStrictEqual(nextFullscreenFilmstripState(enteredOpen, false), { open: true, restoreOpen: null })

  const enteredCollapsed = nextFullscreenFilmstripState({ open: false, restoreOpen: null }, true)
  assert.deepStrictEqual(enteredCollapsed, { open: false, restoreOpen: false })
  assert.deepStrictEqual(nextFullscreenFilmstripState(enteredCollapsed, false), { open: false, restoreOpen: null })

  assert.deepStrictEqual(
    nextFullscreenFilmstripState({ open: true, restoreOpen: false }, false),
    { open: false, restoreOpen: null },
    'manual expansion in fullscreen must not overwrite the pre-fullscreen state'
  )
  assert.deepStrictEqual(
    nextFullscreenFilmstripState({ open: true, restoreOpen: true }, true),
    { open: false, restoreOpen: true },
    'duplicate enter events must remain idempotently collapsed'
  )
  assert.deepStrictEqual(
    nextFullscreenFilmstripState({ open: true, restoreOpen: null }, false),
    { open: true, restoreOpen: null },
    'an unrelated exit event must not invent restore state'
  )
})

test('cloud subtitle picker accepts only folders and safe supported subtitle rows', () => {
  assert.strictEqual(cloudSubtitleEntryType({ id: 'f1', name: 'Folder', kind: 'drive#folder' }), 'folder')
  assert.strictEqual(cloudSubtitleEntryType({ id: 's1', name: 'Captions.ASS', kind: 'drive#file' }), 'subtitle')
  assert.strictEqual(cloudSubtitleEntryType({ id: 'x1', name: 'movie.mp4', kind: 'drive#file' }), '')
  assert.strictEqual(cloudSubtitleEntryType({ id: 'x2', name: '../captions.srt', kind: 'drive#file' }), '')
  assert.strictEqual(cloudSubtitleEntryType({ id: '', name: 'captions.srt', kind: 'drive#file' }), '')
})

test('cloud subtitle picker pages deduplicate ids and reject cycles before committing', () => {
  const first = mergeCloudPickerPage(
    { entries: [], seenIds: new Set(), pageTokens: new Set(), pages: 0 },
    {
      files: [
        { id: 'folder', name: 'Folder', kind: 'drive#folder' },
        { id: 'subtitle', name: 'captions.srt', kind: 'drive#file' },
        { id: 'ignored', name: 'movie.mp4', kind: 'drive#file' },
        { id: 'subtitle', name: 'duplicate.srt', kind: 'drive#file' },
      ],
      nextPageToken: 'page-2',
    }
  )
  assert.deepStrictEqual(first.entries.map((entry) => entry.id), ['folder', 'subtitle'])
  assert.strictEqual(first.nextPageToken, 'page-2')
  assert.throws(
    () => mergeCloudPickerPage(first, { files: [], nextPageToken: 'page-2' }),
    /分页标记重复/
  )
  const bounded = mergeCloudPickerPage(first, {
    files: [{ id: 'last', name: 'last.vtt', kind: 'drive#file' }],
    nextPageToken: 'page-3',
  }, { maxPages: 2, maxRows: 100 })
  assert.strictEqual(bounded.bounded, true)
  assert.strictEqual(bounded.nextPageToken, '')
  assert.throws(() => mergeCloudPickerPage(first, { files: [], nextPageToken: 42 }), /响应无效/)
})
