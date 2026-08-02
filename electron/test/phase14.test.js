const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const test = require('node:test')
const vm = require('node:vm')

const viewerSource = fs.readFileSync(path.join(__dirname, '..', 'renderer', 'media-viewer.js'), 'utf8')

function loadQualityHelpers() {
  const start = viewerSource.indexOf('function qualityResolution')
  const end = viewerSource.indexOf('async function resolveVideoOptions', start)
  assert.ok(start >= 0 && end > start)
  const context = { module: { exports: {} }, Math, Number, String }
  vm.runInNewContext(`${viewerSource.slice(start, end)}\nmodule.exports = { qualityResolution, selectQualityOption }`, context)
  return context.module.exports
}

function loadShowVideoHarness(preferences) {
  const qualityStart = viewerSource.indexOf('function qualityResolution')
  const qualityEnd = viewerSource.indexOf('async function resolveVideoOptions', qualityStart)
  const start = viewerSource.indexOf('async function showVideo')
  const end = viewerSource.indexOf('function setFilmstripOpen', start)
  assert.ok(start >= 0 && end > start)
  const nodes = { '#empty': { hidden: false } }
  const state = {
    video: {
      eventBound: false, qualityOptions: [], quality: 'auto', endPolicy: 'list',
      defaultSubtitle: 'off', subtitle: { visible: false, preference: 'off' },
    },
  }
  const calls = []
  const context = {
    module: { exports: {} },
    state,
    videoControls: { hidden: true },
    videoPlayer: { hidden: true },
    window: {},
    $: (selector) => nodes[selector] || (nodes[selector] = { hidden: false }),
    isCurrent: () => true,
    checked: async (call) => call(),
    invoke: async (scope, method) => method === 'available'
      ? true
      : { ok: true, value: { preferences } },
    resolveVideoOptions: async () => [
      { key: 'r0', label: '1080p', url: 'https://media/1080' },
      { key: 'r1', label: '480p', url: 'https://media/480' },
    ],
    setVideoControlsEnabled: (enabled) => { state.video.controlsEnabled = !!enabled },
    updateSubtitleUi: () => { calls.push('subtitle-ui') },
    updateQualitySelect: () => { calls.push('quality-ui') },
    resetVideoCanvas: () => {},
    setVideoSeek: () => {},
    startCurrentVideoUrl: async () => { calls.push('start') },
    showVideoBusy: () => {},
    __i18nRuntime: { t: () => 'message' },
  }
  vm.runInNewContext(`${viewerSource.slice(qualityStart, qualityEnd)}\n${viewerSource.slice(start, end)}\nmodule.exports = { showVideo }`, context)
  return { ...context.module.exports, state, calls }
}

function loadEofHarness(policy) {
  const start = viewerSource.indexOf('async function handleEof')
  const end = viewerSource.indexOf('function handlePlayerEvent', start)
  assert.ok(start >= 0 && end > start)
  const events = []
  const context = {
    module: { exports: {} },
    state: { video: { endPolicy: policy, paused: false, duration: 12 }, index: 0, gallery: [{ id: 'a' }, { id: 'b' }] },
    isCurrentVideoContext: () => true,
    applyVideoSnapshot: (snapshot) => { events.push(['snapshot', snapshot]) },
    endPlaybackAction: require('../renderer/media-viewer').endPlaybackAction,
    checked: async (call) => call(),
    invoke: async () => ({ ok: true, value: { paused: false } }),
    openGalleryIndex: async (index) => { events.push(['open', index]) },
    reportControlError: (message) => { events.push(['error', message]) },
  }
  vm.runInNewContext(`${viewerSource.slice(start, end)}\nmodule.exports = { handleEof }`, context)
  return { ...context.module.exports, events }
}

function loadExternalHandlerHarness() {
  const start = viewerSource.indexOf("const external = $('#externalPlayerBtn')")
  const end = viewerSource.indexOf("document.addEventListener('pointermove'", start)
  assert.ok(start >= 0 && end > start)
  const external = { onclick: null }
  const copied = []
  const errors = []
  const context = {
    module: { exports: {} },
    state: { video: { currentUrl: 'https://media/current' } },
    $: (selector) => selector === '#externalPlayerBtn' ? external : null,
    checked: async (call) => {
      const result = await call()
      if (!result || !result.ok) throw new Error((result && result.reason) || 'failed')
      return result.value
    },
    invoke: async () => ({ ok: false, reason: 'external player unavailable' }),
    window: { pikpak: { writeClipboard: async (value) => { copied.push(value); return { ok: true } } } },
    reportControlError: (message) => errors.push(message),
  }
  vm.runInNewContext(`function bindExternal() { ${viewerSource.slice(start, end)} }\nmodule.exports = { bindExternal }`, context)
  context.module.exports.bindExternal()
  return { external, copied, errors }
}

test('official external pages are fixed allowlist entries', () => {
  const { OFFICIAL_PAGES } = require('../services')
  assert.match(OFFICIAL_PAGES.feedback, /^https:\/\//)
  assert.match(OFFICIAL_PAGES.telegramBot, /^https:\/\//)
  assert.equal(Object.prototype.hasOwnProperty.call(OFFICIAL_PAGES, 'arbitrary'), false)
})

test('defaultQuality selects the nearest rendition and preserves stable tie order', () => {
  const { selectQualityOption } = loadQualityHelpers()
  const options = [{ key: 'first', label: '1080p' }, { key: 'second', label: '360p' }]
  assert.equal(selectQualityOption(options, '720p').key, 'first')
  assert.equal(selectQualityOption(options, '4k').key, 'first')
})

test('video preferences are consumed by the real showVideo function', async () => {
  const paused = loadShowVideoHarness({ defaultQuality: '480p', defaultSubtitle: 'off', autoPlayNext: false })
  await paused.showVideo(() => true)
  assert.equal(paused.state.video.quality, 'r1')
  assert.equal(paused.state.video.endPolicy, 'pause')
  assert.equal(paused.state.video.subtitle.visible, false)

  const subtitles = loadShowVideoHarness({ defaultQuality: '1080p', defaultSubtitle: 'en', autoPlayNext: true })
  await subtitles.showVideo(() => true)
  assert.equal(subtitles.state.video.quality, 'r0')
  assert.equal(subtitles.state.video.endPolicy, 'list')
  assert.equal(subtitles.state.video.subtitle.visible, true)
})

test('EOF policy executes pause versus the next gallery item', async () => {
  const pause = loadEofHarness('pause')
  await pause.handleEof({})
  assert.equal(pause.events.some((event) => event[0] === 'open'), false)
  const next = loadEofHarness('list')
  await next.handleEof({})
  assert.deepEqual(next.events.find((event) => event[0] === 'open'), ['open', 1])
})

test('external-player failure executes the Main clipboard fallback', async () => {
  const harness = loadExternalHandlerHarness()
  await harness.external.onclick()
  assert.deepEqual(harness.copied, ['https://media/current'])
  assert.deepEqual(harness.errors, ['external player unavailable'])
})
