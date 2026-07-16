const test = require('node:test')
const assert = require('node:assert')
const { SpeedSampler } = require('../services/transfers/speed-sampler')

test('SpeedSampler reports recent monotonic byte deltas', () => {
  const sampler = new SpeedSampler({ windowMs: 2000, maxSamples: 5 })

  assert.strictEqual(sampler.sample(0, 100), 0)
  assert.strictEqual(sampler.sample(100, 1100), 100)
  assert.strictEqual(sampler.sample(300, 2100), 150)
  assert.strictEqual(sampler.sample(600, 4100), 150)
})

test('SpeedSampler resets on byte or clock regression and protects zero time spans', () => {
  const sampler = new SpeedSampler()

  assert.strictEqual(sampler.sample(100, 1000), 0)
  assert.strictEqual(sampler.sample(200, 1000), 0)
  assert.strictEqual(sampler.sample(300, 2000), 200)
  assert.strictEqual(sampler.sample(50, 3000), 0)
  assert.strictEqual(sampler.sample(150, 4000), 100)
  assert.strictEqual(sampler.sample(200, 3500), 0)
})

test('SpeedSampler ignores unchanged and malformed samples', () => {
  const sampler = new SpeedSampler()

  assert.strictEqual(sampler.sample(0, 0), 0)
  assert.strictEqual(sampler.sample(0, 500), 0)
  assert.strictEqual(sampler.sample(Number.NaN, 1000), 0)
  assert.strictEqual(sampler.sample(100, Number.NaN), 0)
  assert.strictEqual(sampler.sample(100, 1000), 100)
  sampler.reset()
  assert.strictEqual(sampler.speed(), 0)
})
