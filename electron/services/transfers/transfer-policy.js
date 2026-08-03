'use strict'

const DOWNLOAD_CONCURRENCY_VALUES = Object.freeze([1, 2, 3, 5])
const DEFAULT_DOWNLOAD_CONCURRENCY = 3
const DOWNLOAD_SPEED_LIMITS = Object.freeze({ none: 'none', '1m': 1024 * 1024, '5m': 5 * 1024 * 1024, '10m': 10 * 1024 * 1024 })

function normalizeDownloadConcurrency(value) {
  const candidate = Number(value)
  return DOWNLOAD_CONCURRENCY_VALUES.includes(candidate) ? candidate : DEFAULT_DOWNLOAD_CONCURRENCY
}

function normalizeDownloadSpeedLimit(value) {
  const key = String(value || 'none').trim().toLowerCase()
  return Object.prototype.hasOwnProperty.call(DOWNLOAD_SPEED_LIMITS, key) ? key : 'none'
}

function downloadSpeedBytesPerSecond(value) {
  return DOWNLOAD_SPEED_LIMITS[normalizeDownloadSpeedLimit(value)]
}

module.exports = {
  DOWNLOAD_CONCURRENCY_VALUES,
  DEFAULT_DOWNLOAD_CONCURRENCY,
  normalizeDownloadConcurrency,
  DOWNLOAD_SPEED_LIMITS,
  normalizeDownloadSpeedLimit,
  downloadSpeedBytesPerSecond,
}
