const test = require('node:test')
const assert = require('node:assert')
const { EventEmitter } = require('node:events')
const { PlayerService, clampSize, clampVolume, clampSpeed } = require('../services/player/player-service')

class FakeController extends EventEmitter {
  constructor() {
    super()
    FakeController.last = this
    this.disposed = false
    this.url = ''
    this.volumeValue = 100
    this.speedValue = 1
    this.positionValue = 0
    this.durationValue = 0
    this.pausedValue = false
  }

  createSoftwareRenderer(width, height) {
    const options = arguments[2] || {}
    this.renderer = { width, height, format: 'rgb0', byteLength: width * height * 4 }
    if (options.shared) {
      this.renderer.shared = true
      this.renderer.buffer = options.buffer || new SharedArrayBuffer(this.renderer.byteLength)
    }
    return this.renderer
  }

  load(url) { this.url = url }
  renderFrame() {
    if (this.renderer && this.renderer.shared) {
      return { shared: true, frameSequence: 7, byteLength: this.renderer.byteLength }
    }
    return Buffer.from([255, 0, 0, 0, 0, 255, 0, 0])
  }
  setVolume(value) { this.volumeValue = value; this.emit('volume', { value }) }
  setSpeed(value) { this.speedValue = value; this.emit('speed', { value }) }
  setPaused(value) { this.pausedValue = !!value; this.emit('paused', { value: this.pausedValue }) }
  seek(value) { this.positionValue = value; this.emit('position', { value }) }
  position() { return this.positionValue }
  duration() { return this.durationValue }
  paused() { return this.pausedValue }
  dispose() { this.disposed = true }
}

test('player service clamps user-facing numeric controls', () => {
  assert.strictEqual(clampSize(12, 640), 64)
  assert.strictEqual(clampSize(4000, 640), 1920)
  assert.strictEqual(clampVolume(142), 100)
  assert.strictEqual(clampVolume(-8), 0)
  assert.strictEqual(clampSpeed(0.1), 0.25)
  assert.strictEqual(clampSpeed(5), 4)
})

test('player service starts mpv, forwards events, and returns frame buffers', () => {
  const events = []
  const service = new PlayerService({ Controller: FakeController, width: 160, height: 90 })
  service.on('event', (event) => events.push(event))

  const snapshot = service.start('file:///sample.mp4', {
    title: 'Sample',
    fileId: 'f1',
    volume: 42,
    speed: 1.25,
  })

  assert.strictEqual(snapshot.active, true)
  assert.deepStrictEqual(snapshot.current, { url: 'file:///sample.mp4', fileId: 'f1', title: 'Sample' })
  assert.strictEqual(snapshot.renderer.width, 160)
  assert.strictEqual(FakeController.last.url, 'file:///sample.mp4')
  assert.strictEqual(FakeController.last.volumeValue, 42)
  assert.strictEqual(FakeController.last.speedValue, 1.25)

  FakeController.last.durationValue = 12
  FakeController.last.emit('duration', { value: 12 })
  FakeController.last.emit('frame-ready')
  assert.ok(events.some((event) => event.type === 'duration' && event.value === 12))
  assert.ok(events.some((event) => event.type === 'frame-ready'))

  const frame = service.renderFrame()
  assert.strictEqual(frame.width, 160)
  assert.strictEqual(frame.height, 90)
  assert.strictEqual(frame.format, 'rgb0')
  assert.ok(Buffer.isBuffer(frame.pixels))

  assert.strictEqual(service.setPaused(true).paused, true)
  assert.strictEqual(service.seek(3).position, 3)
  assert.strictEqual(service.setVolume(9).volume, 9)
  assert.strictEqual(service.setSpeed(2).speed, 2)

  service.stop()
  assert.strictEqual(FakeController.last.disposed, true)
  assert.strictEqual(service.snapshot().active, false)
})

test('player service exposes shared frame buffer once and keeps event snapshots metadata-only', () => {
  const events = []
  const service = new PlayerService({ Controller: FakeController, width: 160, height: 90 })
  service.on('event', (event) => events.push(event))

  const snapshot = service.start('file:///sample.mp4', {
    title: 'Sample',
    fileId: 'f1',
    sharedFrames: true,
  })

  assert.strictEqual(snapshot.renderer.shared, true)
  assert.ok(snapshot.renderer.buffer instanceof SharedArrayBuffer)
  assert.strictEqual(snapshot.renderer.byteLength, 160 * 90 * 4)

  FakeController.last.emit('frame-ready')
  const ready = events.find((event) => event.type === 'frame-ready')
  assert.ok(ready)
  assert.strictEqual(ready.snapshot.renderer.shared, true)
  assert.strictEqual(ready.snapshot.renderer.buffer, undefined)

  const frame = service.renderFrame()
  assert.deepStrictEqual(frame, {
    width: 160,
    height: 90,
    format: 'rgb0',
    byteLength: 160 * 90 * 4,
    shared: true,
    frameSequence: 7,
    renderMs: 0,
  })

  service.stop()
})

test('player service accepts renderer-owned shared frame buffers without echoing them', () => {
  const service = new PlayerService({ Controller: FakeController, width: 160, height: 90 })
  const frameBuffer = new SharedArrayBuffer(160 * 90 * 4)

  assert.deepStrictEqual(service.probeSharedFrameBuffer(frameBuffer), {
    supported: true,
    byteLength: 160 * 90 * 4,
  })

  const snapshot = service.start('file:///sample.mp4', {
    title: 'Sample',
    fileId: 'f1',
    sharedFrames: true,
    frameBuffer,
  })

  assert.strictEqual(snapshot.renderer.shared, true)
  assert.strictEqual(snapshot.renderer.buffer, undefined)
  assert.strictEqual(FakeController.last.renderer.buffer, frameBuffer)

  const frame = service.renderFrame()
  assert.strictEqual(frame.shared, true)
  assert.strictEqual(frame.byteLength, 160 * 90 * 4)

  service.stop()
})
