'use strict'

const { performance } = require('node:perf_hooks')

class SpeedSampler {
  constructor(options = {}) {
    this.windowMs = Math.max(100, Number(options.windowMs) || 3000)
    this.maxSamples = Math.max(2, Math.trunc(Number(options.maxSamples) || 30))
    this.clock = typeof options.clock === 'function' ? options.clock : () => performance.now()
    this.samples = []
  }

  reset() {
    this.samples.length = 0
  }

  sample(bytes, time = this.clock()) {
    const nextBytes = Number(bytes)
    const nextTime = Number(time)
    if (!Number.isFinite(nextBytes) || nextBytes < 0 || !Number.isFinite(nextTime)) return this.speed()

    const last = this.samples.at(-1)
    if (last && (nextBytes < last.bytes || nextTime < last.time)) {
      this.samples = [{ time: nextTime, bytes: nextBytes }]
      return 0
    }
    if (last && nextBytes === last.bytes) return this.speed()

    this.samples.push({ time: nextTime, bytes: nextBytes })
    const cutoff = nextTime - this.windowMs
    while (this.samples.length > 2 && this.samples[0].time < cutoff) this.samples.shift()
    while (this.samples.length > this.maxSamples) this.samples.shift()
    return this.speed()
  }

  speed() {
    if (this.samples.length < 2) return 0
    const first = this.samples[0]
    const last = this.samples.at(-1)
    const elapsedMs = last.time - first.time
    const byteDelta = last.bytes - first.bytes
    if (elapsedMs <= 0 || byteDelta <= 0) return 0
    return byteDelta * 1000 / elapsedMs
  }
}

module.exports = { SpeedSampler }
