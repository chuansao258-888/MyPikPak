'use strict';

(function () {
  function pixelBytes(value) {
    if (!value) return new Uint8Array()
    if (value instanceof Uint8Array) return value
    if (value instanceof ArrayBuffer) return new Uint8Array(value)
    if (Array.isArray(value)) return Uint8Array.from(value)
    if (value.type === 'Buffer' && Array.isArray(value.data)) return Uint8Array.from(value.data)
    if (Array.isArray(value.data)) return Uint8Array.from(value.data)
    return new Uint8Array()
  }

  function sharedBytes(value) {
    return typeof SharedArrayBuffer === 'function' && value instanceof SharedArrayBuffer
      ? new Uint8Array(value)
      : null
  }

  function workerSource() {
    return `
      let canvas = null
      let ctx = null
      let shared = null

      function ensureSize(width, height) {
        if (!canvas) return false
        if (canvas.width !== width) canvas.width = width
        if (canvas.height !== height) canvas.height = height
        if (!ctx) ctx = canvas.getContext('2d')
        return !!ctx
      }

      function asBytes(value) {
        if (!value) return new Uint8Array()
        if (value instanceof Uint8Array) return value
        if (value instanceof ArrayBuffer) return new Uint8Array(value)
        if (Array.isArray(value)) return Uint8Array.from(value)
        if (value.type === 'Buffer' && Array.isArray(value.data)) return Uint8Array.from(value.data)
        if (Array.isArray(value.data)) return Uint8Array.from(value.data)
        return new Uint8Array()
      }

      function draw(frame) {
        const width = Number(frame && frame.width || 0)
        const height = Number(frame && frame.height || 0)
        if (width <= 0 || height <= 0 || !ensureSize(width, height)) return
        const source = frame.shared ? shared : asBytes(frame.pixels)
        const length = width * height * 4
        if (!source || source.length < length) return
        const rgba = new Uint8ClampedArray(length)
        rgba.set(source.subarray(0, length))
        for (let i = 3; i < rgba.length; i += 4) rgba[i] = 255
        ctx.putImageData(new ImageData(rgba, width, height), 0, 0)
        postMessage({ type: 'drawn' })
      }

      onmessage = (event) => {
        const data = event.data || {}
        if (data.type === 'init') {
          canvas = data.canvas
          ctx = canvas && canvas.getContext('2d')
        } else if (data.type === 'configure') {
          if (typeof SharedArrayBuffer === 'function' && data.buffer instanceof SharedArrayBuffer) shared = new Uint8Array(data.buffer)
          ensureSize(Number(data.width || 0), Number(data.height || 0))
        } else if (data.type === 'reset') {
          if (ctx && canvas) ctx.clearRect(0, 0, canvas.width, canvas.height)
        } else if (data.type === 'draw') {
          draw(data.frame || {})
        }
      }
    `
  }

  function makeWorker(canvas, onDrawn) {
    if (!canvas || typeof canvas.transferControlToOffscreen !== 'function' || typeof Worker !== 'function') {
      return null
    }
    try {
      const blob = new Blob([workerSource()], { type: 'text/javascript' })
      const url = URL.createObjectURL(blob)
      const worker = new Worker(url)
      URL.revokeObjectURL(url)
      worker.onmessage = (event) => {
        if (event.data && event.data.type === 'drawn') onDrawn()
      }
      const offscreen = canvas.transferControlToOffscreen()
      worker.postMessage({ type: 'init', canvas: offscreen }, [offscreen])
      return worker
    } catch {
      return null
    }
  }

  class PlayerCanvasPump {
    constructor(options) {
      this.canvas = options.canvas
      this.player = options.player
      this.onBusy = typeof options.onBusy === 'function' ? options.onBusy : () => {}
      this.shared = null
      this.renderer = null
      this.worker = makeWorker(this.canvas, () => this._markDrawn())
      this.ctx = this.worker || !this.canvas ? null : this.canvas.getContext('2d')
    }

    configure(renderer) {
      if (!renderer) return false
      this.renderer = renderer
      const width = Number(renderer.width || 0)
      const height = Number(renderer.height || 0)
      if (renderer.shared) {
        this.shared = sharedBytes(renderer.buffer)
        if (!this.shared) return false
      } else {
        this.shared = null
      }
      if (this.worker) {
        try {
          this.worker.postMessage({
            type: 'configure',
            width,
            height,
            buffer: renderer.buffer,
          })
        } catch {
          return false
        }
      } else if (this.canvas && width > 0 && height > 0) {
        if (this.canvas.width !== width) this.canvas.width = width
        if (this.canvas.height !== height) this.canvas.height = height
      }
      return true
    }

    reset() {
      this.shared = null
      this.renderer = null
      if (this.player) this.player.classList.remove('has-frame')
      if (this.worker) {
        this.worker.postMessage({ type: 'reset' })
        return
      }
      if (this.ctx && this.canvas) this.ctx.clearRect(0, 0, this.canvas.width, this.canvas.height)
    }

    draw(frame) {
      if (!frame) return false
      const width = Number(frame.width || (this.renderer && this.renderer.width) || 0)
      const height = Number(frame.height || (this.renderer && this.renderer.height) || 0)
      const source = frame.shared ? this.shared : pixelBytes(frame.pixels)
      const length = width * height * 4
      if (width <= 0 || height <= 0 || !source || source.length < length) return false
      const drawFrame = {
        width,
        height,
        shared: !!frame.shared,
        pixels: null,
      }
      if (this.worker) {
        if (frame.shared) {
          this.worker.postMessage({ type: 'draw', frame: drawFrame })
        } else {
          const copy = source.slice(0, length)
          drawFrame.pixels = copy
          this.worker.postMessage({ type: 'draw', frame: drawFrame }, [copy.buffer])
        }
        return true
      }
      if (!this.canvas || !this.ctx) return false
      if (this.canvas.width !== width) this.canvas.width = width
      if (this.canvas.height !== height) this.canvas.height = height
      const rgba = new Uint8ClampedArray(length)
      rgba.set(source.subarray(0, length))
      for (let i = 3; i < rgba.length; i += 4) rgba[i] = 255
      this.ctx.putImageData(new ImageData(rgba, width, height), 0, 0)
      this._markDrawn()
      return true
    }

    _markDrawn() {
      if (this.player) this.player.classList.add('has-frame')
      this.onBusy(false)
    }
  }

  window.PikPakPlayerCanvas = {
    create(options) {
      return new PlayerCanvasPump(options || {})
    },
  }
})()
