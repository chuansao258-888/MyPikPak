'use strict'

class DecompressService {
  constructor(options = {}) {
    this.client = options.client
    this.sleep = options.sleep || ((ms) => new Promise(resolve => setTimeout(resolve, ms)))
    this.maxPolls = 200
  }
  async poll(taskId, options = {}) {
    const signal = options.signal
    const generation = options.generation
    for (let count = 0; count < this.maxPolls; count += 1) {
      if (signal && signal.aborted) return { ok: false, code: 'decompress_cancelled', reason: 'decompress request was cancelled' }
      if (typeof options.isCurrent === 'function' && !options.isCurrent(generation)) return { ok: false, code: 'decompress_stale', reason: 'decompress request is stale' }
      const value = await this.client.decompressProgress(taskId, { signal })
      if (value && ['COMPLETE', 'FAILED', 'ERROR', 'CANCELED'].includes(String(value.state).toUpperCase())) return value
      await this.sleep(3000)
    }
    return { ok: false, code: 'decompress_budget_exceeded', reason: 'decompress progress budget exceeded' }
  }
}
module.exports = { DecompressService }
