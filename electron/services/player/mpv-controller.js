'use strict'

const { EventEmitter } = require('node:events')
const fs = require('node:fs')
const path = require('node:path')

function repoRoot() {
  return path.resolve(__dirname, '..', '..', '..')
}

function mpvDllPath() {
  if (process.resourcesPath) {
    const packaged = path.join(process.resourcesPath, 'third_party', 'mpv', 'libmpv-2.dll')
    if (fs.existsSync(packaged)) return packaged
  }
  return path.join(repoRoot(), 'third_party', 'mpv', 'libmpv-2.dll')
}

function addonPath() {
  const file = path.resolve(__dirname, '..', '..', 'native', 'mpv-addon', 'build', 'Release', 'mpv-addon.node')
  if (file.includes('app.asar')) return file.replace('app.asar', 'app.asar.unpacked')
  return file
}

function loadNativeAddon() {
  const file = addonPath()
  if (!fs.existsSync(file)) return null
  return require(file)
}

class MpvController extends EventEmitter {
  constructor(options = {}) {
    super()
    const native = options.nativeAddon || loadNativeAddon()
    if (!native) throw new Error('mpv native addon is not built')
    const dllPath = options.dllPath || mpvDllPath()
    this._native = new native.NativeMpvController(dllPath, (event) => {
      if (!event || !event.type) return
      if (event.type === 'error') {
        this.emit('mpv-error', event)
        if (this.listenerCount('error') > 0) this.emit('error', event)
        return
      }
      this.emit(event.type, event)
    })
  }

  available() { return this._native.available() }
  position() { return this._native.position() }
  duration() { return this._native.duration() }
  paused() { return this._native.paused() }
  volume() { return this._native.volume() }
  load(url) { return this._native.load(url) }
  stop() { return this._native.stop() }
  setPaused(paused) { return this._native.setPaused(!!paused) }
  seek(seconds) { return this._native.seek(Number(seconds) || 0) }
  setVolume(volume) { return this._native.setVolume(Number(volume) || 0) }
  setSpeed(speed) { return this._native.setSpeed(Number(speed) || 1) }
  createSoftwareRenderer(width, height, options) { return this._native.createSoftwareRenderer(width, height, options || {}) }
  renderFrame() { return this._native.renderFrame() }
  destroyRenderer() { return this._native.destroyRenderer() }
  dispose() {
    if (this._native) this._native.dispose()
    this._native = null
  }
}

module.exports = {
  MpvController,
  addonPath,
  loadNativeAddon,
  mpvDllPath,
}
