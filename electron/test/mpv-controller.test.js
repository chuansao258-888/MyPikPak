const test = require('node:test')
const assert = require('node:assert')
const { spawnSync } = require('node:child_process')
const fs = require('node:fs')
const os = require('node:os')
const path = require('node:path')
const { pathToFileURL } = require('node:url')
const {
  MpvController,
  addonPath,
  loadNativeAddon,
  mpvDllPath,
} = require('../services/player/mpv-controller')
const { PlayerService } = require('../services/player/player-service')

const nativeAvailable = !!loadNativeAddon()

function waitFor(predicate, timeoutMs = 5000) {
  const started = Date.now()
  return new Promise((resolve, reject) => {
    const tick = () => {
      if (predicate()) {
        resolve()
        return
      }
      if (Date.now() - started > timeoutMs) {
        reject(new Error('timed out waiting for mpv event'))
        return
      }
      setTimeout(tick, 25)
    }
    tick()
  })
}

function makeSampleVideo(t) {
  const ffmpeg = spawnSync('ffmpeg', ['-version'], { encoding: 'utf8' })
  if (ffmpeg.status !== 0) {
    t.skip('ffmpeg is not available for mpv media smoke')
    return ''
  }
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'pikpak-mpv-'))
  const file = path.join(dir, 'sample.mp4')
  const out = spawnSync('ffmpeg', [
    '-y',
    '-v', 'error',
    '-f', 'lavfi',
    '-i', 'testsrc=size=64x64:rate=5',
    '-t', '1',
    '-pix_fmt', 'yuv420p',
    '-an',
    file,
  ], { encoding: 'utf8' })
  assert.strictEqual(out.status, 0, out.stderr)
  return file
}

function makeDualAudioVideo(t) {
  const ffmpeg = spawnSync('ffmpeg', ['-version'], { encoding: 'utf8' })
  if (ffmpeg.status !== 0) {
    t.skip('ffmpeg is not available for mpv track smoke')
    return null
  }
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'pikpak-mpv-tracks-'))
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }))
  const video = path.join(dir, 'dual-audio.mkv')
  const subtitle = path.join(dir, 'captions.srt')
  fs.writeFileSync(subtitle, '1\n00:00:00,000 --> 00:00:01,000\nPikPak subtitle test\n')
  const out = spawnSync('ffmpeg', [
    '-y', '-v', 'error',
    '-f', 'lavfi', '-i', 'testsrc=size=64x64:rate=5',
    '-f', 'lavfi', '-i', 'sine=frequency=440:sample_rate=44100',
    '-f', 'lavfi', '-i', 'sine=frequency=660:sample_rate=44100',
    '-t', '1.5', '-map', '0:v', '-map', '1:a', '-map', '2:a',
    '-metadata:s:a:0', 'title=English', '-metadata:s:a:0', 'language=eng',
    '-metadata:s:a:1', 'title=Japanese', '-metadata:s:a:1', 'language=jpn',
    '-c:v', 'libx264', '-pix_fmt', 'yuv420p', '-c:a', 'aac', video,
  ], { encoding: 'utf8' })
  assert.strictEqual(out.status, 0, out.stderr)
  return { video, subtitle }
}

function bufferHasVisiblePixels(frame) {
  for (let offset = 0; offset + 2 < frame.length; offset += 4 * 17) {
    if (frame[offset] + frame[offset + 1] + frame[offset + 2] > 48) return true
  }
  return false
}

test('mpv wrapper resolves the bundled dll path', () => {
  assert.ok(mpvDllPath().endsWith('third_party\\mpv\\libmpv-2.dll') || mpvDllPath().endsWith('third_party/mpv/libmpv-2.dll'))
})

test('mpv wrapper exposes only restricted subtitle, audio, and hardware controls', () => {
  const calls = []
  class NativeController {
    available() { return true }
    loadSubtitle(value) { calls.push(['subtitle', value]) }
    setSubtitleVisibility(value) { calls.push(['sub-visible', value]) }
    setSubtitlePosition(value) { calls.push(['sub-position', value]) }
    setSubtitleScale(value) { calls.push(['sub-scale', value]) }
    audioTracks() { return [{ id: 2, label: 'Audio', selected: true }] }
    setAudioTrack(value) { calls.push(['audio-track', value]) }
    setAudioDelay(value) { calls.push(['audio-delay', value]) }
    setHardwareAcceleration(value) { calls.push(['hwdec', value]) }
    dispose() {}
  }
  const controller = new MpvController({ nativeAddon: { NativeMpvController: NativeController }, dllPath: 'fake.dll' })
  controller.loadSubtitle('captions.srt')
  controller.setSubtitleVisibility(false)
  controller.setSubtitlePosition(10)
  controller.setSubtitleScale(1.2)
  assert.deepStrictEqual(controller.audioTracks(), [{ id: 2, label: 'Audio', selected: true }])
  controller.setAudioTrack(2)
  controller.setAudioDelay(0.1)
  controller.setHardwareAcceleration(false)
  assert.deepStrictEqual(calls, [
    ['subtitle', 'captions.srt'], ['sub-visible', false], ['sub-position', 10], ['sub-scale', 1.2],
    ['audio-track', 2], ['audio-delay', 0.1], ['hwdec', false],
  ])
  assert.strictEqual(controller.command, undefined)
  assert.strictEqual(controller.setProperty, undefined)
  controller.dispose()
})

test('mpv native addon initializes command surface', { skip: nativeAvailable ? false : `native addon not built at ${addonPath()}` }, async () => {
  const events = []
  const controller = new MpvController()
  controller.on('available', (event) => events.push(event))
  controller.on('speed', (event) => events.push(event))
  controller.on('mpv-error', (event) => events.push(event))
  try {
    assert.strictEqual(controller.available(), true)
    assert.strictEqual(controller.volume(), 100)

    controller.setPaused(true)
    assert.strictEqual(controller.paused(), true)

    controller.setVolume(142)
    assert.strictEqual(controller.volume(), 100)

    controller.setSpeed(1.5)
    await waitFor(() => events.some((event) => event.type === 'speed' && event.value === 1.5))

    controller.load('')
    await new Promise((resolve) => setTimeout(resolve, 25))
    assert.ok(events.some((event) => event.type === 'error' && event.message.includes('empty')))
    assert.ok(events.some((event) => event.type === 'available') || controller.available())
  } finally {
    controller.dispose()
  }
})

test('mpv native addon loads generated local media and observes properties', { skip: nativeAvailable ? false : `native addon not built at ${addonPath()}` }, async (t) => {
  const sample = makeSampleVideo(t)
  if (!sample) return
  const events = []
  const controller = new MpvController()
  controller.on('duration', (event) => events.push(event))
  controller.on('position', (event) => events.push(event))
  controller.on('paused', (event) => events.push(event))
  controller.on('mpv-error', (event) => events.push(event))
  try {
    controller.load(pathToFileURL(sample).toString())
    await waitFor(() => controller.duration() > 0 || events.some((event) => event.type === 'error'), 10000)
    assert.ok(!events.some((event) => event.type === 'error'), events.find((event) => event.type === 'error')?.message)
    assert.ok(controller.duration() > 0)

    controller.setPaused(true)
    await waitFor(() => controller.paused() === true)
    assert.strictEqual(controller.paused(), true)

    controller.seek(0.2)
    controller.setVolume(42)
    assert.strictEqual(controller.volume(), 42)
    controller.stop()
    await waitFor(() => controller.position() === 0)
  } finally {
    controller.dispose()
  }
})

test('mpv-backed player restart restores playback after file-loaded without native errors', { skip: nativeAvailable ? false : `native addon not built at ${addonPath()}` }, async (t) => {
  const sample = makeSampleVideo(t)
  if (!sample) return
  const url = pathToFileURL(sample).toString()
  const service = new PlayerService({ width: 160, height: 120 })
  const events = []
  service.on('event', (event) => events.push(event))
  try {
    service.start(url, { fileId: 'f1', duration: 1, sharedFrames: false })
    await waitFor(() => events.some((event) => event.type === 'tracks-changed'), 10000)
    service.seek(0.2)
    service.setPaused(true)
    const loadedCount = events.filter((event) => event.type === 'tracks-changed').length

    const restarted = service.restart(url, { fileId: 'f1', duration: 1, sharedFrames: false })
    assert.strictEqual(restarted.active, true)
    assert.strictEqual(restarted.position, 0.2)
    assert.strictEqual(restarted.paused, true)
    await waitFor(
      () => events.filter((event) => event.type === 'tracks-changed').length > loadedCount ||
        events.some((event) => event.type === 'error'),
      10000
    )
    await new Promise((resolve) => setTimeout(resolve, 100))
    assert.deepStrictEqual(events.filter((event) => event.type === 'error'), [])
    assert.strictEqual(service.snapshot().active, true)
    assert.strictEqual(service.snapshot().paused, true)
  } finally {
    service.stop()
  }
})

test('mpv-backed player exposes EOF as a stable paused terminal state', { skip: nativeAvailable ? false : `native addon not built at ${addonPath()}` }, async (t) => {
  const sample = makeSampleVideo(t)
  if (!sample) return
  const service = new PlayerService({ width: 160, height: 120 })
  const events = []
  service.on('event', (event) => events.push(event))
  try {
    service.start(pathToFileURL(sample).toString(), { fileId: 'f1', duration: 1, sharedFrames: false })
    await waitFor(() => events.some((event) => event.type === 'tracks-changed'), 10000)
    service.seek(0.8)
    service.setPaused(false)
    await waitFor(() => events.some((event) => event.type === 'eof'), 10000)
    await new Promise((resolve) => setTimeout(resolve, 100))
    assert.deepStrictEqual(events.filter((event) => event.type === 'error'), [])
    assert.strictEqual(service.snapshot().paused, true)
    assert.ok(service.snapshot().position >= service.snapshot().duration)
  } finally {
    service.stop()
  }
})

test('mpv native addon exposes real audio tracks and applies bounded media settings', { skip: nativeAvailable ? false : `native addon not built at ${addonPath()}` }, async (t) => {
  const fixture = makeDualAudioVideo(t)
  if (!fixture) return
  let tracksChanged = false
  const errors = []
  const controller = new MpvController()
  controller.on('tracks-changed', () => { tracksChanged = true })
  controller.on('mpv-error', (event) => errors.push(event.message))
  try {
    controller.setHardwareAcceleration(false)
    controller.load(pathToFileURL(fixture.video).toString())
    await waitFor(() => tracksChanged || errors.length, 10000)
    assert.deepStrictEqual(errors, [])
    const tracks = controller.audioTracks()
    assert.strictEqual(tracks.length, 2)
    assert.deepStrictEqual(tracks.map((track) => track.id), [1, 2])
    assert.ok(tracks.some((track) => track.selected))
    controller.setAudioTrack(2)
    controller.setAudioDelay(0.1)
    controller.loadSubtitle(fixture.subtitle)
    controller.setSubtitleVisibility(true)
    controller.setSubtitlePosition(0)
    controller.setSubtitleScale(1.2)
    controller.setHardwareAcceleration(true)
  } finally {
    controller.dispose()
  }
})

test('mpv software renderer produces visible frame buffers', { skip: nativeAvailable ? false : `native addon not built at ${addonPath()}` }, async (t) => {
  const sample = makeSampleVideo(t)
  if (!sample) return
  const events = []
  let frameReadyCount = 0
  const controller = new MpvController()
  controller.on('duration', (event) => events.push(event))
  controller.on('frame-ready', () => { frameReadyCount += 1 })
  controller.on('mpv-error', (event) => events.push(event))
  try {
    const renderer = controller.createSoftwareRenderer(160, 120)
    assert.deepStrictEqual(renderer, {
      width: 160,
      height: 120,
      format: 'rgb0',
      byteLength: 160 * 120 * 4,
    })

    controller.load(pathToFileURL(sample).toString())
    await waitFor(() => controller.duration() > 0 || events.some((event) => event.type === 'error'), 10000)
    assert.ok(!events.some((event) => event.type === 'error'), events.find((event) => event.type === 'error')?.message)
    await waitFor(() => frameReadyCount > 0, 10000)

    let frame = Buffer.alloc(0)
    for (let attempt = 0; attempt < 30; attempt += 1) {
      frame = controller.renderFrame()
      assert.ok(Buffer.isBuffer(frame))
      assert.strictEqual(frame.length, 160 * 120 * 4)
      if (bufferHasVisiblePixels(frame)) break
      await new Promise((resolve) => setTimeout(resolve, 50))
    }
    assert.ok(bufferHasVisiblePixels(frame), 'rendered frame should contain visible RGB data')

    controller.destroyRenderer()
    assert.throws(() => controller.renderFrame(), /renderer is not initialized/)
  } finally {
    controller.dispose()
  }
})

test('mpv software renderer can render into a shared frame buffer', { skip: nativeAvailable ? false : `native addon not built at ${addonPath()}` }, async (t) => {
  const sample = makeSampleVideo(t)
  if (!sample) return
  const events = []
  let frameReadyCount = 0
  const controller = new MpvController()
  controller.on('duration', (event) => events.push(event))
  controller.on('frame-ready', () => { frameReadyCount += 1 })
  controller.on('mpv-error', (event) => events.push(event))
  try {
    const renderer = controller.createSoftwareRenderer(160, 120, { shared: true })
    assert.strictEqual(renderer.width, 160)
    assert.strictEqual(renderer.height, 120)
    assert.strictEqual(renderer.format, 'rgb0')
    assert.strictEqual(renderer.byteLength, 160 * 120 * 4)
    assert.strictEqual(renderer.shared, true)
    assert.ok(renderer.buffer instanceof SharedArrayBuffer)

    controller.load(pathToFileURL(sample).toString())
    await waitFor(() => controller.duration() > 0 || events.some((event) => event.type === 'error'), 10000)
    assert.ok(!events.some((event) => event.type === 'error'), events.find((event) => event.type === 'error')?.message)
    await waitFor(() => frameReadyCount > 0, 10000)

    let frame = null
    const bytes = new Uint8Array(renderer.buffer)
    for (let attempt = 0; attempt < 30; attempt += 1) {
      frame = controller.renderFrame()
      assert.strictEqual(frame.shared, true)
      assert.strictEqual(frame.byteLength, 160 * 120 * 4)
      if (bufferHasVisiblePixels(bytes)) break
      await new Promise((resolve) => setTimeout(resolve, 50))
    }
    assert.ok(frame.frameSequence > 0)
    assert.ok(bufferHasVisiblePixels(bytes), 'shared frame buffer should contain visible RGB data')
  } finally {
    controller.dispose()
  }
})
