'use strict'

const fs = require('node:fs')
const { EventEmitter } = require('node:events')
const { MpvController, loadNativeAddon, mpvDllPath } = require('./mpv-controller')

function clampSize(value, fallback) {
  const n = Math.floor(Number(value) || fallback)
  if (n < 64) return 64
  if (n > 1920) return 1920
  return n
}

function clampVolume(value) {
  const n = Math.round(Number(value))
  if (!Number.isFinite(n)) return 80
  return Math.max(0, Math.min(100, n))
}

function clampSpeed(value) {
  const n = Number(value)
  if (!Number.isFinite(n)) return 1
  return Math.max(0.25, Math.min(4, n))
}

class PlayerService extends EventEmitter {
  constructor(options = {}) {
    super()
    this._Controller = options.Controller || MpvController
    this._defaultWidth = clampSize(options.width, 640)
    this._defaultHeight = clampSize(options.height, 360)
    this._controller = null
    this._renderer = null
    this._rendererBufferFromCaller = false
    this._current = null
    this._volume = 80
    this._speed = 1
    this._paused = false
    this._position = 0
    this._duration = 0
  }

  available() {
    try {
      return !!loadNativeAddon() && fs.existsSync(mpvDllPath())
    } catch {
      return false
    }
  }

  start(url, meta = {}) {
    if (!url || typeof url !== 'string') throw new Error('media url is required')
    this.stop({ silent: true })
    const controller = new this._Controller()
    this._controller = controller
    this._current = {
      url,
      fileId: meta.fileId || '',
      title: meta.title || '视频',
    }
    this._position = 0
    this._duration = Number(meta.duration || 0)
    this._paused = false
    this._volume = clampVolume(meta.volume == null ? this._volume : meta.volume)
    this._speed = clampSpeed(meta.speed == null ? this._speed : meta.speed)
    try {
      this._wireController(controller)
      const width = clampSize(meta.width, this._defaultWidth)
      const height = clampSize(meta.height, this._defaultHeight)
      this._renderer = controller.createSoftwareRenderer(
        width,
        height,
        { shared: meta.sharedFrames === true, buffer: meta.frameBuffer }
      )
      this._rendererBufferFromCaller = !!(meta.sharedFrames === true && meta.frameBuffer)
      controller.setVolume(this._volume)
      if (typeof controller.setSpeed === 'function') controller.setSpeed(this._speed)
      controller.load(url)
      this._emit({ type: 'started' })
      return this.snapshot({ includeFrameBuffer: !this._rendererBufferFromCaller })
    } catch (err) {
      this._rendererBufferFromCaller = false
      this._disposeController()
      throw err
    }
  }

  stop(options = {}) {
    const hadController = !!this._controller
    this._disposeController()
    this._renderer = null
    this._rendererBufferFromCaller = false
    this._current = null
    this._position = 0
    this._duration = 0
    this._paused = false
    if (hadController && !options.silent) this._emit({ type: 'stopped' })
    return this.snapshot()
  }

  setPaused(paused) {
    this._requireController().setPaused(!!paused)
    this._paused = !!paused
    this._emit({ type: 'paused', value: this._paused })
    return this.snapshot()
  }

  seek(seconds) {
    const value = Math.max(0, Number(seconds) || 0)
    this._requireController().seek(value)
    this._position = value
    this._emit({ type: 'position', value })
    return this.snapshot()
  }

  setVolume(volume) {
    this._volume = clampVolume(volume)
    this._requireController().setVolume(this._volume)
    this._emit({ type: 'volume', value: this._volume })
    return this.snapshot()
  }

  setSpeed(speed) {
    this._speed = clampSpeed(speed)
    const controller = this._requireController()
    if (typeof controller.setSpeed !== 'function') throw new Error('player speed is not supported')
    controller.setSpeed(this._speed)
    this._emit({ type: 'speed', value: this._speed })
    return this.snapshot()
  }

  renderFrame() {
    const controller = this._requireController()
    if (!this._renderer) throw new Error('renderer is not initialized')
    const rendered = controller.renderFrame()
    const frame = {
      width: this._renderer.width,
      height: this._renderer.height,
      format: this._renderer.format,
      byteLength: this._renderer.byteLength,
    }
    if (rendered && rendered.shared) {
      return {
        ...frame,
        shared: true,
        frameSequence: rendered.frameSequence || 0,
        renderMs: rendered.renderMs || 0,
      }
    }
    return { ...frame, pixels: rendered }
  }

  probeSharedFrameBuffer(buffer) {
    const supported = isSharedFrameBuffer(buffer)
    return {
      supported,
      byteLength: supported ? buffer.byteLength : 0,
    }
  }

  snapshot(options = {}) {
    return {
      available: this.available(),
      active: !!this._controller,
      current: this._current ? { ...this._current } : null,
      renderer: this._renderer ? this._rendererSnapshot(!!options.includeFrameBuffer) : null,
      position: this._readNumber('position', this._position),
      duration: this._readNumber('duration', this._duration),
      paused: this._readBool('paused', this._paused),
      volume: this._volume,
      speed: this._speed,
    }
  }

  _wireController(controller) {
    controller.on('duration', (event) => {
      this._duration = Number(event.value || 0)
      this._emit({ type: 'duration', value: this._duration })
    })
    controller.on('position', (event) => {
      this._position = Number(event.value || 0)
      this._emit({ type: 'position', value: this._position })
    })
    controller.on('paused', (event) => {
      this._paused = !!event.value
      this._emit({ type: 'paused', value: this._paused })
    })
    controller.on('volume', (event) => {
      this._volume = clampVolume(event.value)
      this._emit({ type: 'volume', value: this._volume })
    })
    controller.on('speed', (event) => {
      this._speed = clampSpeed(event.value)
      this._emit({ type: 'speed', value: this._speed })
    })
    controller.on('frame-ready', () => this._emit({ type: 'frame-ready' }))
    controller.on('eof', () => this._emit({ type: 'eof' }))
    controller.on('mpv-error', (event) => this._emit({ type: 'error', message: event.message || 'mpv error' }))
  }

  _emit(event) {
    this.emit('event', { ...event, snapshot: this.snapshot() })
  }

  _rendererSnapshot(includeFrameBuffer) {
    const renderer = { ...this._renderer }
    if (!includeFrameBuffer) delete renderer.buffer
    return renderer
  }

  _requireController() {
    if (!this._controller) throw new Error('player is not active')
    return this._controller
  }

  _disposeController() {
    if (!this._controller) return
    const controller = this._controller
    this._controller = null
    if (typeof controller.removeAllListeners === 'function') controller.removeAllListeners()
    if (typeof controller.dispose === 'function') controller.dispose()
  }

  _readNumber(method, fallback) {
    try {
      if (this._controller && typeof this._controller[method] === 'function') {
        const value = Number(this._controller[method]())
        if (Number.isFinite(value)) return value
      }
    } catch {
      /* Snapshot should stay cheap and best-effort. */
    }
    return fallback
  }

  _readBool(method, fallback) {
    try {
      if (this._controller && typeof this._controller[method] === 'function') {
        return !!this._controller[method]()
      }
    } catch {
      /* Snapshot should stay cheap and best-effort. */
    }
    return fallback
  }
}

function isSharedFrameBuffer(buffer) {
  if (!buffer || typeof buffer.byteLength !== 'number') return false
  if (typeof SharedArrayBuffer === 'function' && buffer instanceof SharedArrayBuffer) return true
  return Object.prototype.toString.call(buffer) === '[object SharedArrayBuffer]'
}

module.exports = { PlayerService, clampSize, clampVolume, clampSpeed, isSharedFrameBuffer }
