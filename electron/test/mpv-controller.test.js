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

function bufferHasVisiblePixels(frame) {
  for (let offset = 0; offset + 2 < frame.length; offset += 4 * 17) {
    if (frame[offset] + frame[offset + 1] + frame[offset + 2] > 48) return true
  }
  return false
}

test('mpv wrapper resolves the bundled dll path', () => {
  assert.ok(mpvDllPath().endsWith('third_party\\mpv\\libmpv-2.dll') || mpvDllPath().endsWith('third_party/mpv/libmpv-2.dll'))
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
