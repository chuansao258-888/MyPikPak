'use strict'

const fs = require('node:fs')
const path = require('node:path')
const { EventEmitter } = require('node:events')
const { MpvController, loadNativeAddon, mpvDllPath } = require('./mpv-controller')
const { validateCloudSubtitleRequest } = require('./cloud-subtitle-loader')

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

function boundedNumber(value, min, max, label) {
  const number = Number(value)
  if (!Number.isFinite(number) || number < min || number > max) {
    throw new Error(`${label} must be between ${min} and ${max}`)
  }
  return number
}

function normalizeAudioTracks(value) {
  if (!Array.isArray(value)) return []
  return value.map((track) => ({
    id: Number(track && track.id),
    label: String((track && track.label) || `音轨 ${track && track.id}`),
    language: String((track && track.language) || ''),
    codec: String((track && track.codec) || ''),
    selected: !!(track && track.selected),
  })).filter((track) => Number.isInteger(track.id))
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
    this._pendingPlaybackRestore = null
    this._current = null
    this._volume = 80
    this._speed = 1
    this._paused = false
    this._ended = false
    this._position = 0
    this._duration = 0
    this._subtitle = null
    this._audioTracks = []
    this._audioSelectedId = null
    this._audioDelay = 0
    this._defaultHardwareAcceleration = options.hardwareAcceleration !== false
    this._hardwareAcceleration = this._defaultHardwareAcceleration
    this._tracksReady = false
    this._cloudSubtitleLoader = options.cloudSubtitleLoader || null
    this._cloudSubtitleGeneration = 0
    this._cloudLoadAbortController = null
  }

  available() {
    try {
      return !!loadNativeAddon() && fs.existsSync(mpvDllPath())
    } catch {
      return false
    }
  }

  start(url, meta = {}) {
    const nextFileId = String(meta.fileId || '')
    return this._start(url, meta, {
      preserveMediaState: !!(this._current && nextFileId && this._current.fileId === nextFileId),
    })
  }

  _start(url, meta = {}, options = {}) {
    if (!url || typeof url !== 'string') throw new Error('media url is required')
    const preserveMediaState = options.preserveMediaState === true
    this.stop({ silent: true, preserveMediaState })
    if (typeof meta.hardwareAcceleration === 'boolean') {
      this._hardwareAcceleration = meta.hardwareAcceleration
    }
    const controller = new this._Controller()
    this._controller = controller
    this._current = {
      url,
      fileId: meta.fileId || '',
      title: meta.title || '视频',
      mimeType: meta.mimeType || '',
    }
    this._position = 0
    this._duration = Number(meta.duration || 0)
    this._paused = false
    this._ended = false
    this._pendingPlaybackRestore = options.playbackRestore
      ? {
          position: Math.max(0, Number(options.playbackRestore.position) || 0),
          duration: Math.max(0, Number(options.playbackRestore.duration) || 0),
          paused: !!options.playbackRestore.paused,
        }
      : null
    this._volume = clampVolume(meta.volume == null ? this._volume : meta.volume)
    this._speed = clampSpeed(meta.speed == null ? this._speed : meta.speed)
    try {
      this._wireController(controller)
      if (typeof controller.setHardwareAcceleration === 'function') {
        controller.setHardwareAcceleration(this._hardwareAcceleration)
      }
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
      if (preserveMediaState) this._restoreMediaState(controller)
      this._emit({ type: 'started' })
      return this.snapshot({ includeFrameBuffer: !this._rendererBufferFromCaller })
    } catch (err) {
      this._rendererBufferFromCaller = false
      this._pendingPlaybackRestore = null
      this._disposeController()
      this._current = null
      this._renderer = null
      throw err
    }
  }

  restart(url, meta = {}) {
    if (!this._current) throw new Error('player is not active')
    const requestedFileId = String(meta.fileId || '')
    if (requestedFileId && requestedFileId !== String(this._current.fileId || '')) {
      throw new Error('player restart file does not match the active media')
    }
    const previous = this._restartSnapshot()
    try {
      const started = this._start(url, {
        ...meta,
        fileId: previous.current.fileId,
        title: meta.title || previous.current.title,
        mimeType: meta.mimeType || previous.current.mimeType,
        volume: previous.volume,
        speed: previous.speed,
      }, { preserveMediaState: true, playbackRestore: previous })
      return this.snapshot({ includeFrameBuffer: !!(started.renderer && started.renderer.buffer) })
    } catch (restartError) {
      try {
        const rollbackMeta = {
          ...meta,
          fileId: previous.current.fileId,
          title: previous.current.title,
          mimeType: previous.current.mimeType,
          volume: previous.volume,
          speed: previous.speed,
          hardwareAcceleration: previous.hardwareAcceleration,
        }
        if (previous.renderer && previous.renderer.shared && previous.renderer.buffer) {
          rollbackMeta.sharedFrames = true
          rollbackMeta.frameBuffer = previous.renderer.buffer
        } else {
          rollbackMeta.sharedFrames = false
          delete rollbackMeta.frameBuffer
        }
        this._start(previous.current.url, rollbackMeta, {
          preserveMediaState: true,
          playbackRestore: previous,
        })
      } catch {
        this._invalidateCloudSubtitleLoad()
        this._resetMediaState()
        const error = new Error('player restart and rollback failed')
        error.code = 'player_restart_rollback_failed'
        throw error
      }
      const error = new Error('player restart failed; previous playback restored')
      error.code = 'player_restart_rolled_back'
      throw error
    }
  }

  stop(options = {}) {
    const hadController = !!this._controller
    if (!options.preserveMediaState) this._invalidateCloudSubtitleLoad()
    this._disposeController()
    this._renderer = null
    this._rendererBufferFromCaller = false
    this._pendingPlaybackRestore = null
    this._current = null
    this._position = 0
    this._duration = 0
    this._paused = false
    this._ended = false
    this._tracksReady = false
    this._audioTracks = []
    if (!options.preserveMediaState) this._resetMediaState()
    if (!options.preserveMediaState && this._cloudSubtitleLoader) {
      this._cloudSubtitleLoader.retryCleanup()
    }
    if (hadController && !options.silent) this._emit({ type: 'stopped' })
    return this.snapshot()
  }

  dispose() {
    this.stop({ silent: true })
    if (this._cloudSubtitleLoader) this._cloudSubtitleLoader.releaseAll()
  }

  setPaused(paused) {
    this._requireController().setPaused(!!paused)
    this._paused = !!paused
    if (!this._paused) this._ended = false
    this._emit({ type: 'paused', value: this._paused })
    return this.snapshot()
  }

  seek(seconds) {
    const value = Math.max(0, Number(seconds) || 0)
    this._requireController().seek(value)
    this._ended = false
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

  loadSubtitle(filePath) {
    const controller = this._requireController()
    const extension = path.extname(String(filePath || '')).toLowerCase()
    if (!['.srt', '.ass', '.ssa', '.vtt'].includes(extension)) {
      throw new Error('unsupported subtitle format')
    }
    let stat
    try {
      stat = fs.statSync(filePath)
    } catch {
      throw new Error('subtitle file is unavailable')
    }
    if (!stat.isFile()) throw new Error('subtitle file is unavailable')
    this._invalidateCloudSubtitleLoad()
    try {
      controller.loadSubtitle(filePath)
    } catch {
      throw new Error('subtitle could not be loaded')
    }
    const previous = this._subtitle
    this._subtitle = {
      fileId: this._current ? this._current.fileId : '',
      path: filePath,
      name: path.basename(filePath),
      temporary: false,
      visible: true,
      position: 100,
      scale: 1,
    }
    this._retireSubtitle(previous)
    this._emit({ type: 'subtitle-loaded', name: this._subtitle.name })
    return { loaded: true, name: this._subtitle.name }
  }

  async loadCloudSubtitle(subtitleFileId, subtitleName, expectedMediaFileId) {
    if (!this._cloudSubtitleLoader) {
      throw serviceError('cloud subtitle loading is unavailable', 'cloud_subtitle_unavailable')
    }
    const request = validateCloudSubtitleRequest(subtitleFileId, subtitleName, expectedMediaFileId)
    this._requireExpectedMedia(request.expectedMediaFileId)
    this._invalidateCloudSubtitleLoad()
    const generation = this._cloudSubtitleGeneration
    const abortController = new AbortController()
    this._cloudLoadAbortController = abortController
    let candidate = null
    try {
      candidate = await this._cloudSubtitleLoader.download(
        request.subtitleFileId,
        request.subtitleName,
        { signal: abortController.signal }
      )
      this._requireCurrentCloudRequest(generation, request.expectedMediaFileId)
      try {
        this._requireController().loadSubtitle(candidate.path)
      } catch {
        throw serviceError('subtitle could not be loaded', 'subtitle_load_failed')
      }
      const previous = this._subtitle
      this._subtitle = {
        fileId: request.expectedMediaFileId,
        path: candidate.path,
        name: request.subtitleName,
        temporary: true,
        visible: true,
        position: 100,
        scale: 1,
      }
      candidate = null
      this._retireSubtitle(previous)
      this._cloudSubtitleLoader.retryCleanup()
      this._emit({ type: 'subtitle-loaded', name: this._subtitle.name })
      return { loaded: true, name: this._subtitle.name }
    } catch (error) {
      if (candidate) {
        this._cloudSubtitleLoader.release(candidate.path)
        this._cloudSubtitleLoader.retryCleanup()
      }
      if (!this._cloudRequestIsCurrent(generation, request.expectedMediaFileId)) {
        throw serviceError('cloud subtitle request is stale', 'cloud_subtitle_stale')
      }
      if (error && error.code) throw error
      throw serviceError('cloud subtitle could not be loaded', 'cloud_subtitle_load_failed')
    } finally {
      if (generation === this._cloudSubtitleGeneration && this._cloudLoadAbortController === abortController) {
        this._cloudLoadAbortController = null
      }
    }
  }

  setSubtitleVisibility(visible) {
    if (!this._subtitle) throw new Error('subtitle is not loaded')
    const value = !!visible
    this._requireController().setSubtitleVisibility(value)
    this._subtitle.visible = value
    this._emit({ type: 'subtitle', value: this._subtitleSnapshot() })
    return this.snapshot()
  }

  setSubtitlePosition(position) {
    if (!this._subtitle) throw new Error('subtitle is not loaded')
    const value = boundedNumber(position, 0, 100, 'subtitle position')
    this._requireController().setSubtitlePosition(value)
    this._subtitle.position = value
    this._emit({ type: 'subtitle', value: this._subtitleSnapshot() })
    return this.snapshot()
  }

  setSubtitleScale(scale) {
    if (!this._subtitle) throw new Error('subtitle is not loaded')
    const value = boundedNumber(scale, 0.5, 2, 'subtitle scale')
    this._requireController().setSubtitleScale(value)
    this._subtitle.scale = value
    this._emit({ type: 'subtitle', value: this._subtitleSnapshot() })
    return this.snapshot()
  }

  audioTracks() {
    return this._tracksReady ? this._audioTracks.map((track) => ({ ...track })) : []
  }

  setAudioTrack(trackId) {
    const id = Number(trackId)
    if (!this._tracksReady || !this._audioTracks.some((track) => track.id === id)) {
      throw new Error('audio track is unavailable')
    }
    this._requireController().setAudioTrack(id)
    this._audioSelectedId = id
    this._audioTracks = this._audioTracks.map((track) => ({ ...track, selected: track.id === id }))
    this._emit({ type: 'audio-track', value: id })
    return this.snapshot()
  }

  setAudioDelay(delay) {
    const value = boundedNumber(delay, -30, 30, 'audio delay')
    this._requireController().setAudioDelay(value)
    this._audioDelay = value
    this._emit({ type: 'audio-delay', value })
    return this.snapshot()
  }

  setHardwareAcceleration(enabled) {
    const value = !!enabled
    this._requireController().setHardwareAcceleration(value)
    this._hardwareAcceleration = value
    this._defaultHardwareAcceleration = value
    this._emit({ type: 'hardware-acceleration', value })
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
    const pending = this._pendingPlaybackRestore
    return {
      available: this.available(),
      active: !!this._controller,
      current: this._current ? {
        fileId: this._current.fileId,
        title: this._current.title,
        ...(this._current.mimeType ? { mimeType: this._current.mimeType } : {}),
      } : null,
      renderer: this._renderer ? this._rendererSnapshot(!!options.includeFrameBuffer) : null,
      position: pending
        ? pending.position
        : (this._ended && this._duration > 0 ? this._duration : this._readNumber('position', this._position)),
      duration: pending && pending.duration > 0
        ? pending.duration
        : this._readNumber('duration', this._duration),
      paused: pending ? pending.paused : (this._ended || this._readBool('paused', this._paused)),
      volume: this._volume,
      speed: this._speed,
      subtitle: this._subtitleSnapshot(),
      audio: {
        tracks: this.audioTracks(),
        selectedId: this._audioSelectedId,
        delay: this._audioDelay,
      },
      hardwareAcceleration: this._hardwareAcceleration,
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
    controller.on('tracks-changed', () => {
      this._applyPendingPlaybackRestore(controller)
      this._tracksReady = true
      try {
        this._audioTracks = normalizeAudioTracks(controller.audioTracks())
        const selected = this._audioTracks.find((track) => track.selected)
        if (selected) this._audioSelectedId = selected.id
        if (this._audioSelectedId != null && this._audioTracks.some((track) => track.id === this._audioSelectedId)) {
          controller.setAudioTrack(this._audioSelectedId)
          this._audioTracks = this._audioTracks.map((track) => ({
            ...track,
            selected: track.id === this._audioSelectedId,
          }))
        }
      } catch {
        this._audioTracks = []
      }
      this._emit({ type: 'tracks-changed', value: this.audioTracks() })
    })
    controller.on('eof', () => {
      this._ended = true
      this._paused = true
      if (this._duration > 0) this._position = this._duration
      this._emit({ type: 'eof' })
    })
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

  _subtitleSnapshot() {
    if (!this._subtitle) return null
    const { name, visible, position, scale } = this._subtitle
    return { name, visible, position, scale }
  }

  _resetMediaState() {
    this._retireSubtitle(this._subtitle)
    this._subtitle = null
    this._audioSelectedId = null
    this._audioDelay = 0
    this._hardwareAcceleration = this._defaultHardwareAcceleration
  }

  _restoreMediaState(controller) {
    if (this._subtitle) {
      controller.loadSubtitle(this._subtitle.path)
      controller.setSubtitleVisibility(this._subtitle.visible)
      controller.setSubtitlePosition(this._subtitle.position)
      controller.setSubtitleScale(this._subtitle.scale)
    }
    if (typeof controller.setAudioDelay === 'function') controller.setAudioDelay(this._audioDelay)
  }

  _requireExpectedMedia(expectedMediaFileId) {
    if (!this._current || String(this._current.fileId || '') !== String(expectedMediaFileId || '')) {
      throw serviceError('cloud subtitle media does not match active playback', 'cloud_subtitle_media_mismatch')
    }
    this._requireController()
  }

  _cloudRequestIsCurrent(generation, expectedMediaFileId) {
    return generation === this._cloudSubtitleGeneration &&
      !!this._controller && !!this._current &&
      String(this._current.fileId || '') === String(expectedMediaFileId || '')
  }

  _requireCurrentCloudRequest(generation, expectedMediaFileId) {
    if (!this._cloudRequestIsCurrent(generation, expectedMediaFileId)) {
      throw serviceError('cloud subtitle request is stale', 'cloud_subtitle_stale')
    }
  }

  _invalidateCloudSubtitleLoad() {
    this._cloudSubtitleGeneration += 1
    if (this._cloudLoadAbortController) this._cloudLoadAbortController.abort()
    this._cloudLoadAbortController = null
  }

  _retireSubtitle(subtitle) {
    if (!subtitle || !subtitle.temporary || !this._cloudSubtitleLoader) return
    this._cloudSubtitleLoader.release(subtitle.path)
    this._cloudSubtitleLoader.retryCleanup()
  }

  _restartSnapshot() {
    return {
      current: { ...this._current },
      renderer: this._renderer ? { ...this._renderer } : null,
      position: this._ended && this._duration > 0
        ? this._duration
        : this._readNumber('position', this._position),
      duration: Math.max(this._duration, this._readNumber('duration', this._duration)),
      paused: this._ended || this._readBool('paused', this._paused),
      volume: this._volume,
      speed: this._speed,
      hardwareAcceleration: this._hardwareAcceleration,
    }
  }

  _applyPendingPlaybackRestore(controller) {
    const previous = this._pendingPlaybackRestore
    if (!previous || controller !== this._controller) return
    this._pendingPlaybackRestore = null
    this._position = previous.position
    this._duration = Math.max(this._duration, previous.duration)
    this._paused = previous.paused
    if (previous.position > 0) controller.seek(previous.position)
    if (previous.paused) controller.setPaused(true)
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

module.exports = {
  PlayerService,
  clampSize,
  clampVolume,
  clampSpeed,
  boundedNumber,
  normalizeAudioTracks,
  isSharedFrameBuffer,
}

function serviceError(message, code) {
  const error = new Error(message)
  error.code = code
  return error
}
