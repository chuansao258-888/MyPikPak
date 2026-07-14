const test = require('node:test')
const assert = require('node:assert')
const { EventEmitter } = require('node:events')
const fs = require('node:fs')
const os = require('node:os')
const path = require('node:path')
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
    this.audioTrackItems = []
    this.subtitleValues = {}
    this.audioDelayValue = 0
    this.hardwareAccelerationValue = true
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
  loadSubtitle(filePath) { this.subtitlePath = filePath }
  setSubtitleVisibility(value) { this.subtitleValues.visible = value }
  setSubtitlePosition(value) { this.subtitleValues.position = value }
  setSubtitleScale(value) { this.subtitleValues.scale = value }
  audioTracks() { return this.audioTrackItems }
  setAudioTrack(value) { this.audioTrackValue = value }
  setAudioDelay(value) { this.audioDelayValue = value }
  setHardwareAcceleration(value) { this.hardwareAccelerationValue = value }
  dispose() { this.disposed = true }
}

function deferred() {
  let resolve
  let reject
  const promise = new Promise((res, rej) => { resolve = res; reject = rej })
  return { promise, resolve, reject }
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
  assert.deepStrictEqual(snapshot.current, { fileId: 'f1', title: 'Sample' })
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

test('player service loads local subtitles without exposing their path and controls real subtitle state', (t) => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'pikpak-subtitle-'))
  const subtitlePath = path.join(dir, 'captions.srt')
  fs.writeFileSync(subtitlePath, '1\n00:00:00,000 --> 00:00:01,000\nHello\n')
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }))
  const service = new PlayerService({ Controller: FakeController })
  service.start('file:///sample.mp4', { fileId: 'f1' })

  assert.deepStrictEqual(service.loadSubtitle(subtitlePath), { loaded: true, name: 'captions.srt' })
  assert.strictEqual(FakeController.last.subtitlePath, subtitlePath)
  assert.strictEqual(service.snapshot().subtitle.name, 'captions.srt')
  assert.strictEqual(service.snapshot().subtitle.path, undefined)
  assert.strictEqual(service.setSubtitleVisibility(false).subtitle.visible, false)
  assert.strictEqual(service.setSubtitlePosition(0).subtitle.position, 0)
  assert.strictEqual(service.setSubtitleScale(2).subtitle.scale, 2)
  assert.throws(() => service.setSubtitleScale(2.1), /subtitle scale/)
  assert.throws(() => service.loadSubtitle(path.join(dir, 'captions.txt')), /subtitle format/)
  assert.throws(() => service.loadSubtitle(path.join(dir, 'missing.srt')), /subtitle file is unavailable/)
  const rejectedPath = path.join(dir, 'rejected.srt')
  fs.writeFileSync(rejectedPath, 'rejected')
  const loadSubtitle = FakeController.last.loadSubtitle
  FakeController.last.loadSubtitle = () => { throw new Error('native rejected subtitle') }
  assert.throws(() => service.loadSubtitle(rejectedPath), /subtitle could not be loaded/)
  assert.strictEqual(service.snapshot().subtitle.name, 'captions.srt')
  FakeController.last.loadSubtitle = loadSubtitle
  assert.doesNotMatch(JSON.stringify(service.snapshot()), /pikpak-subtitle/)

  service.start('file:///other.mp4', { fileId: 'f2', preserveMediaState: true })
  assert.strictEqual(service.snapshot().subtitle, null, 'public start metadata cannot preserve another file subtitle')
})

test('player service gives the latest cloud subtitle request sole commit authority', async () => {
  const first = deferred()
  const second = deferred()
  const calls = []
  const released = []
  const loader = {
    download(fileId, name, options) {
      calls.push({ fileId, name, signal: options.signal })
      return calls.length === 1 ? first.promise : second.promise
    },
    release(filePath) { released.push(filePath); return true },
    retryCleanup() {},
  }
  const service = new PlayerService({ Controller: FakeController, cloudSubtitleLoader: loader })
  service.start('file:///sample.mp4', { fileId: 'media-id' })

  const older = service.loadCloudSubtitle('subtitle-1', 'one.srt', 'media-id')
  const newer = service.loadCloudSubtitle('subtitle-2', 'two.srt', 'media-id')
  assert.strictEqual(calls[0].signal.aborted, true)
  second.resolve({ path: 'C:\\owned\\two.srt', name: 'two.srt' })
  assert.deepStrictEqual(await newer, { loaded: true, name: 'two.srt' })
  first.resolve({ path: 'C:\\owned\\one.srt', name: 'one.srt' })
  await assert.rejects(older, { code: 'cloud_subtitle_stale' })

  assert.strictEqual(FakeController.last.subtitlePath, 'C:\\owned\\two.srt')
  assert.strictEqual(service.snapshot().subtitle.name, 'two.srt')
  assert.deepStrictEqual(released, ['C:\\owned\\one.srt'])
})

test('player service rejects cloud subtitle continuation after media switch and cleans its candidate', async () => {
  const pending = deferred()
  const released = []
  const loader = {
    download(_fileId, _name, options) {
      assert.ok(options.signal)
      return pending.promise
    },
    release(filePath) { released.push(filePath); return true },
    retryCleanup() {},
  }
  const service = new PlayerService({ Controller: FakeController, cloudSubtitleLoader: loader })
  service.start('file:///one.mp4', { fileId: 'media-1' })
  const loading = service.loadCloudSubtitle('subtitle-id', 'captions.srt', 'media-1')
  service.start('file:///two.mp4', { fileId: 'media-2' })
  pending.resolve({ path: 'C:\\owned\\captions.srt', name: 'captions.srt' })

  await assert.rejects(loading, { code: 'cloud_subtitle_stale' })
  assert.deepStrictEqual(released, ['C:\\owned\\captions.srt'])
  assert.strictEqual(service.snapshot().subtitle, null)
  assert.strictEqual(FakeController.last.subtitlePath, undefined)
})

test('player service keeps prior subtitle on failed replacement and retires owned cloud files only after commit', async (t) => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'pikpak-subtitle-transaction-'))
  const localPath = path.join(dir, 'local.srt')
  fs.writeFileSync(localPath, 'local')
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }))
  const released = []
  let candidate = { path: 'C:\\owned\\cloud-one.srt', name: 'cloud-one.srt' }
  const loader = {
    async download() { return candidate },
    release(filePath) { released.push(filePath); return true },
    retryCleanup() {},
  }
  const service = new PlayerService({ Controller: FakeController, cloudSubtitleLoader: loader })
  service.start('file:///sample.mp4', { fileId: 'media-id' })
  service.loadSubtitle(localPath)
  const controller = FakeController.last
  const originalLoad = controller.loadSubtitle.bind(controller)
  controller.loadSubtitle = (filePath) => {
    if (filePath === candidate.path) throw new Error('private native failure')
    originalLoad(filePath)
  }

  await assert.rejects(
    service.loadCloudSubtitle('subtitle-1', 'cloud-one.srt', 'media-id'),
    { code: 'subtitle_load_failed' }
  )
  assert.strictEqual(service.snapshot().subtitle.name, 'local.srt')
  assert.deepStrictEqual(released, ['C:\\owned\\cloud-one.srt'])

  controller.loadSubtitle = originalLoad
  candidate = { path: 'C:\\owned\\cloud-two.srt', name: 'cloud-two.srt' }
  await service.loadCloudSubtitle('subtitle-2', 'cloud-two.srt', 'media-id')
  assert.strictEqual(service.snapshot().subtitle.name, 'cloud-two.srt')
  assert.deepStrictEqual(released, ['C:\\owned\\cloud-one.srt'])

  service.loadSubtitle(localPath)
  assert.strictEqual(service.snapshot().subtitle.name, 'local.srt')
  assert.deepStrictEqual(released, ['C:\\owned\\cloud-one.srt', 'C:\\owned\\cloud-two.srt'])
})

test('player service retains committed cloud subtitle across same-file restart and releases it on stop', async () => {
  const released = []
  const loader = {
    async download() { return { path: 'C:\\owned\\captions.srt', name: 'captions.srt' } },
    release(filePath) { released.push(filePath); return true },
    retryCleanup() {},
  }
  const service = new PlayerService({ Controller: FakeController, cloudSubtitleLoader: loader })
  service.start('file:///sample.mp4', { fileId: 'media-id' })
  await service.loadCloudSubtitle('subtitle-id', 'captions.srt', 'media-id')
  service.restart('file:///sample-hd.mp4', { fileId: 'media-id' })
  assert.deepStrictEqual(released, [])
  assert.strictEqual(FakeController.last.subtitlePath, 'C:\\owned\\captions.srt')

  service.stop()
  assert.deepStrictEqual(released, ['C:\\owned\\captions.srt'])
  assert.strictEqual(service.snapshot().subtitle, null)
})

test('stop during a pending cloud load retries cleanup after the stale candidate arrives', async () => {
  const pending = deferred()
  const events = []
  const loader = {
    download() { return pending.promise },
    release(filePath) { events.push(['release', filePath]); return false },
    retryCleanup() { events.push(['retry']) },
    releaseAll() { events.push(['releaseAll']) },
  }
  const service = new PlayerService({ Controller: FakeController, cloudSubtitleLoader: loader })
  service.start('file:///sample.mp4', { fileId: 'media-id' })
  const loading = service.loadCloudSubtitle('subtitle-id', 'captions.srt', 'media-id')
  events.length = 0

  service.stop()
  pending.resolve({ path: 'C:\\owned\\late.srt', name: 'captions.srt' })
  await assert.rejects(loading, { code: 'cloud_subtitle_stale' })
  assert.deepStrictEqual(events, [
    ['retry'],
    ['release', 'C:\\owned\\late.srt'],
    ['retry'],
  ])
})

test('player disposal stops playback and releases every loader-owned temporary file', () => {
  const events = []
  const loader = {
    release() { events.push('release'); return true },
    retryCleanup() { events.push('retry') },
    releaseAll() { events.push('releaseAll') },
  }
  const service = new PlayerService({ Controller: FakeController, cloudSubtitleLoader: loader })
  service.start('file:///sample.mp4', { fileId: 'media-id' })
  events.length = 0
  service.dispose()
  assert.strictEqual(service.snapshot().active, false)
  assert.deepStrictEqual(events, ['retry', 'releaseAll'])
})

test('player service refreshes audio tracks only after file-loaded and bounds audio delay', () => {
  const events = []
  const service = new PlayerService({ Controller: FakeController })
  service.on('event', (event) => events.push(event))
  service.start('file:///sample.mp4', { fileId: 'f1' })
  FakeController.last.audioTrackItems = [
    { id: 1, label: 'English', selected: true },
    { id: 2, label: 'Japanese', selected: false },
  ]
  assert.deepStrictEqual(service.audioTracks(), [])
  FakeController.last.emit('tracks-changed')
  assert.strictEqual(service.audioTracks().length, 2)
  assert.strictEqual(events.at(-1).type, 'tracks-changed')
  assert.strictEqual(service.setAudioTrack(2).audio.selectedId, 2)
  assert.strictEqual(service.setAudioDelay(-30).audio.delay, -30)
  assert.strictEqual(service.setAudioDelay(30).audio.delay, 30)
  assert.throws(() => service.setAudioDelay(30.1), /audio delay/)
  assert.throws(() => service.setAudioTrack(99), /audio track/)
})

test('player service applies hardware acceleration and rolls a failed restart back', () => {
  class RestartController extends FakeController {
    load(url) {
      if (url.includes('broken')) throw new Error('new URL failed')
      super.load(url)
    }
  }
  const service = new PlayerService({ Controller: RestartController })
  const oldFrameBuffer = new SharedArrayBuffer(640 * 360 * 4)
  const failedFrameBuffer = new SharedArrayBuffer(640 * 360 * 4)
  service.start('file:///old.mp4', {
    fileId: 'f1',
    hardwareAcceleration: true,
    sharedFrames: true,
    frameBuffer: oldFrameBuffer,
  })
  service.seek(4)
  service.setPaused(true)
  assert.strictEqual(service.snapshot().hardwareAcceleration, true)
  assert.throws(
    () => service.restart('file:///broken.mp4', {
      fileId: 'f1',
      hardwareAcceleration: false,
      sharedFrames: true,
      frameBuffer: failedFrameBuffer,
    }),
    /restart failed; previous playback restored/
  )
  assert.deepStrictEqual(service.snapshot().current, { fileId: 'f1', title: '视频' })
  assert.strictEqual(service.snapshot().hardwareAcceleration, true)
  assert.strictEqual(service.snapshot().position, 4)
  assert.strictEqual(service.snapshot().paused, true)
  assert.strictEqual(FakeController.last.renderer.buffer, oldFrameBuffer, 'rollback reuses the buffer already bound by Renderer')
})

test('player service restores restart position only after the replacement file is loaded', () => {
  const service = new PlayerService({ Controller: FakeController })
  service.start('file:///sample.mp4', { fileId: 'f1', duration: 12 })
  service.seek(4)
  service.setPaused(true)

  const snapshot = service.restart('file:///sample-hd.mp4', { fileId: 'f1', duration: 12 })
  const replacement = FakeController.last
  assert.strictEqual(snapshot.position, 4)
  assert.strictEqual(snapshot.duration, 12)
  assert.strictEqual(snapshot.paused, true)
  assert.strictEqual(replacement.positionValue, 0, 'seek waits for file-loaded')
  assert.strictEqual(replacement.pausedValue, false, 'pause waits for file-loaded')

  replacement.emit('tracks-changed')
  assert.strictEqual(replacement.positionValue, 4)
  assert.strictEqual(replacement.pausedValue, true)
})

test('player service keeps EOF paused until playback is explicitly restarted', () => {
  const events = []
  const service = new PlayerService({ Controller: FakeController })
  service.on('event', (event) => events.push(event))
  service.start('file:///sample.mp4', { fileId: 'f1', duration: 12 })
  FakeController.last.durationValue = 12
  FakeController.last.emit('duration', { value: 12 })
  FakeController.last.positionValue = 11.9
  FakeController.last.emit('position', { value: 11.9 })

  FakeController.last.emit('eof')
  FakeController.last.emit('position', { value: 11.9 })
  FakeController.last.emit('paused', { value: false })
  assert.strictEqual(events.find((event) => event.type === 'eof').snapshot.paused, true)
  assert.strictEqual(service.snapshot().position, 12)
  assert.strictEqual(service.snapshot().paused, true)

  const restarted = service.restart('file:///sample-hd.mp4', { fileId: 'f1', duration: 12 })
  const replacement = FakeController.last
  assert.strictEqual(restarted.position, 12)
  assert.strictEqual(restarted.paused, true)
  assert.strictEqual(replacement.positionValue, 0, 'EOF restore waits for file-loaded')
  assert.strictEqual(replacement.pausedValue, false, 'EOF pause restore waits for file-loaded')
  replacement.emit('tracks-changed')
  assert.strictEqual(replacement.positionValue, 12)
  assert.strictEqual(replacement.pausedValue, true)

  service.seek(0)
  service.setPaused(false)
  assert.strictEqual(service.snapshot().position, 0)
  assert.strictEqual(service.snapshot().paused, false)
})

test('player restart rejects a different file id without carrying media state across files', () => {
  const service = new PlayerService({ Controller: FakeController })
  service.start('file:///old.mp4', { fileId: 'f1' })
  service.setAudioDelay(0.4)
  const activeController = FakeController.last

  assert.throws(
    () => service.restart('file:///other.mp4', { fileId: 'f2' }),
    /does not match the active media/
  )
  assert.strictEqual(FakeController.last, activeController)
  assert.deepStrictEqual(service.snapshot().current, { fileId: 'f1', title: '视频' })
  assert.strictEqual(service.snapshot().audio.delay, 0.4)
})

test('player service enters an explicit inactive state when restart and rollback both fail', () => {
  class DoubleFailureController extends FakeController {
    load(url) {
      DoubleFailureController.loads += 1
      if (DoubleFailureController.loads > 1) throw new Error('load failed')
      super.load(url)
    }
  }
  DoubleFailureController.loads = 0
  const service = new PlayerService({ Controller: DoubleFailureController })
  service.start('file:///old.mp4', { fileId: 'f1' })

  assert.throws(
    () => service.restart('file:///new.mp4', { fileId: 'f1', hardwareAcceleration: false }),
    (error) => error && error.code === 'player_restart_rollback_failed'
  )
  const snapshot = service.snapshot()
  assert.strictEqual(snapshot.active, false)
  assert.strictEqual(snapshot.current, null)
  assert.strictEqual(snapshot.renderer, null)
})
