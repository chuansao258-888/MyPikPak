'use strict'

const MAX_DELAY = 0x7fffffff

class RateLimiter {
  constructor(rate = 'none', options = {}) {
    this.clock = typeof options.clock === 'function'
      ? options.clock
      : () => (globalThis.performance && typeof globalThis.performance.now === 'function' ? globalThis.performance.now() : Date.now())
    this.schedule = typeof options.scheduler === 'function' ? options.scheduler : setTimeout
    this.cancelSchedule = typeof options.cancelScheduler === 'function' ? options.cancelScheduler : clearTimeout
    this.rate = 'none'
    this.capacity = 0
    this.tokens = 0
    this.lastAt = this.clock()
    this.queue = []
    this.timer = null
    this.timerGeneration = 0
    this.disposed = false
    this.setRate(rate)
  }

  _assertRate(rate) {
    if (rate === 'none') return
    if (!Number.isFinite(rate) || rate <= 0) throw new TypeError('rate must be none or a finite positive number')
  }

  _assertBytes(bytes) {
    if (!Number.isSafeInteger(bytes) || bytes < 0) throw new TypeError('bytes must be a finite non-negative safe integer')
  }

  _clearTimer() {
    if (this.timer !== null) {
      this.cancelSchedule(this.timer)
      this.timer = null
    }
  }

  _refill(now = this.clock()) {
    if (this.rate !== 'none') {
      const elapsed = Math.max(0, now - this.lastAt) / 1000
      if (elapsed > 0) this.tokens = Math.min(this.capacity, this.tokens + elapsed * this.rate)
    }
    this.lastAt = now
  }

  _scheduleWake() {
    if (this.disposed || this.timer !== null || !this.queue.length || this.rate === 'none') return
    const delay = Math.min(MAX_DELAY, Math.max(0, Math.ceil((-this.tokens / this.rate) * 1000)))
    const generation = this.timerGeneration
    this.timer = this.schedule(() => {
      this.timer = null
      if (this.disposed || generation !== this.timerGeneration) return
      this._drain()
    }, delay)
  }

  _drain() {
    if (this.disposed || this.rate === 'none') return
    this._refill()
    while (this.queue.length && this.tokens >= 0) {
      const waiter = this.queue.shift()
      if (waiter.signal && waiter.onAbort) waiter.signal.removeEventListener('abort', waiter.onAbort)
      if (waiter.settled) continue
      waiter.settled = true
      waiter.resolve()
    }
    if (this.queue.length) this._scheduleWake()
    else this._clearTimer()
  }

  acquire(bytes, signal) {
    this._assertBytes(bytes)
    if (this.disposed) return Promise.reject(new Error('rate limiter disposed'))
    if (this.rate === 'none' || bytes === 0) return Promise.resolve()
    if (signal && signal.aborted) return Promise.reject(Object.assign(new Error('aborted'), { name: 'AbortError' }))
    this._refill()
    this.tokens -= bytes
    return new Promise((resolve, reject) => {
      const waiter = { resolve, reject, signal, onAbort: null, settled: false }
      const abort = () => {
        if (this.disposed || waiter.settled) return
        const index = this.queue.indexOf(waiter)
        if (index < 0) return
        this.queue.splice(index, 1)
        waiter.settled = true
        waiter.reject(Object.assign(new Error('aborted'), { name: 'AbortError' }))
        if (index === 0) {
          this._clearTimer()
          this.timerGeneration += 1
          this._drain()
        }
      }
      waiter.onAbort = abort
      if (signal) signal.addEventListener('abort', abort, { once: true })
      this.queue.push(waiter)
      this._drain()
    })
  }

  setRate(rate) {
    this._assertRate(rate)
    if (this.disposed || rate === this.rate) return rate
    this._refill()
    if (rate === 'none') {
      this._clearTimer()
      this.timerGeneration += 1
      this.rate = 'none'
      this.capacity = 0
      this.tokens = 0
      this.lastAt = this.clock()
      const waiters = this.queue.splice(0)
      for (const waiter of waiters) {
        if (waiter.signal && waiter.onAbort) waiter.signal.removeEventListener('abort', waiter.onAbort)
        if (!waiter.settled) { waiter.settled = true; waiter.resolve() }
      }
      return rate
    }
    const wasNone = this.rate === 'none'
    this.capacity = rate
    this.tokens = wasNone ? this.capacity : Math.min(this.tokens, this.capacity)
    this.rate = rate
    this._clearTimer()
    this.timerGeneration += 1
    this.lastAt = this.clock()
    this._drain()
    return rate
  }

  dispose() {
    if (this.disposed) return
    this._clearTimer()
    this.timerGeneration += 1
    this.disposed = true
    const waiters = this.queue.splice(0)
    for (const waiter of waiters) {
      if (waiter.signal && waiter.onAbort) waiter.signal.removeEventListener('abort', waiter.onAbort)
      if (!waiter.settled) { waiter.settled = true; waiter.reject(new Error('rate limiter disposed')) }
    }
  }
}

module.exports = { RateLimiter }
