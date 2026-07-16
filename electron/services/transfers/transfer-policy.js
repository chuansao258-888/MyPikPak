'use strict'

const DOWNLOAD_CONCURRENCY_VALUES = Object.freeze([1, 2, 3, 5])
const DEFAULT_DOWNLOAD_CONCURRENCY = 3

function normalizeDownloadConcurrency(value) {
  const candidate = Number(value)
  return DOWNLOAD_CONCURRENCY_VALUES.includes(candidate) ? candidate : DEFAULT_DOWNLOAD_CONCURRENCY
}

module.exports = {
  DOWNLOAD_CONCURRENCY_VALUES,
  DEFAULT_DOWNLOAD_CONCURRENCY,
  normalizeDownloadConcurrency,
}
