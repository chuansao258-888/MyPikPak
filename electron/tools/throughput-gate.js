'use strict'

const fs = require('node:fs')

const GIB = 1024 ** 3
const BANDWIDTH_BASELINE_BYTES_PER_SECOND = 35 * 1024 ** 2
const SCHEMA_VERSION = 2
const GATE_RATIO = 0.8
const DIRECTIONS = ['upload', 'download']
const RECORD_KEYS = ['schemaVersion', 'bandwidthBaselineBytesPerSecond', 'attempts']
const ATTEMPT_KEYS = [
  'direction',
  'run',
  'fileSizeBytes',
  'contentHash',
  'startMonotonic',
  'endMonotonic',
  'elapsedSeconds',
  'throughputBytesPerSecond',
  'valid',
  'invalidReason'
]
const HASH_PATTERN = /^sha256:[a-f0-9]{64}$/
const REASON_PATTERN = /^[a-z][a-z0-9_-]{0,79}$/

class RecordValidationError extends Error {
  constructor(code) {
    super(code)
    this.name = 'RecordValidationError'
    this.code = code
  }
}

function createTemplate() {
  const attempts = []
  for (const direction of DIRECTIONS) {
    for (let run = 1; run <= 3; run += 1) {
      attempts.push({
        direction,
        run,
        fileSizeBytes: null,
        contentHash: null,
        startMonotonic: null,
        endMonotonic: null,
        elapsedSeconds: null,
        throughputBytesPerSecond: null,
        valid: null,
        invalidReason: ''
      })
    }
  }
  return {
    schemaVersion: SCHEMA_VERSION,
    bandwidthBaselineBytesPerSecond: baselineRecord(),
    attempts
  }
}

function evaluateRecord(record) {
  validateRecordShape(record)
  const issues = []
  const seenRuns = new Set()
  const normalizedAttempts = record.attempts.map((attempt, row) => {
    validateAttemptShape(attempt)
    const normalized = { ...attempt }
    const location = { row, direction: attempt.direction, run: attempt.run }
    const runKey = `${attempt.direction}:${attempt.run}`
    if (seenRuns.has(runKey)) issues.push(issue('duplicate_run', location))
    seenRuns.add(runKey)

    if (attempt.valid === null) {
      issues.push(issue('attempt_not_classified', location))
      return normalized
    }
    if (attempt.valid && attempt.invalidReason !== '') {
      throw new RecordValidationError('valid_attempt_has_reason')
    }
    if (!attempt.valid && !attempt.invalidReason) {
      throw new RecordValidationError('invalid_attempt_missing_reason')
    }
    if (!attempt.valid && attempt.invalidReason === 'content_mismatch') {
      issues.push(issue('integrity_failure', location))
    }

    const metrics = deriveMetrics(attempt, location, issues)
    if (metrics) {
      normalized.elapsedSeconds = metrics.elapsedSeconds
      normalized.throughputBytesPerSecond = metrics.throughputBytesPerSecond
    }
    return normalized
  })

  const validAttempts = normalizedAttempts.filter((attempt) =>
    attempt.valid === true &&
    Number.isFinite(attempt.throughputBytesPerSecond) &&
    attempt.throughputBytesPerSecond > 0
  )
  validateControlledFile(validAttempts, issues)

  const directions = Object.fromEntries(DIRECTIONS.map((direction) => [
    direction,
    evaluateDirection(direction, validAttempts, issues)
  ]))
  const directionResults = DIRECTIONS.map((direction) => directions[direction].result)
  const result = directionResults.includes('INCONCLUSIVE')
    ? 'INCONCLUSIVE'
    : directionResults.includes('FAIL') ? 'FAIL' : 'PASS'

  return {
    schemaVersion: SCHEMA_VERSION,
    result,
    thresholdRatio: GATE_RATIO,
    bandwidthBaselineBytesPerSecond: baselineRecord(),
    attempts: normalizedAttempts,
    directions,
    issues
  }
}

function validateRecordShape(record) {
  if (!record || typeof record !== 'object' || Array.isArray(record)) {
    throw new RecordValidationError('record_not_object')
  }
  if (record.schemaVersion !== SCHEMA_VERSION) {
    throw new RecordValidationError('schema_version_unsupported')
  }
  assertExactKeys(record, RECORD_KEYS, 'record_unknown_field')
  validateBaseline(record.bandwidthBaselineBytesPerSecond)
  if (!Array.isArray(record.attempts)) {
    throw new RecordValidationError('attempts_not_array')
  }
}

function validateBaseline(baseline) {
  if (!baseline || typeof baseline !== 'object' || Array.isArray(baseline)) {
    throw new RecordValidationError('bandwidth_baseline_mismatch')
  }
  assertExactKeys(baseline, DIRECTIONS, 'bandwidth_baseline_mismatch')
  if (DIRECTIONS.some((direction) =>
    baseline[direction] !== BANDWIDTH_BASELINE_BYTES_PER_SECOND
  )) {
    throw new RecordValidationError('bandwidth_baseline_mismatch')
  }
}

function validateAttemptShape(attempt) {
  if (!attempt || typeof attempt !== 'object' || Array.isArray(attempt)) {
    throw new RecordValidationError('attempt_not_object')
  }
  assertExactKeys(attempt, ATTEMPT_KEYS, 'attempt_unknown_field')
  if (!DIRECTIONS.includes(attempt.direction)) throw new RecordValidationError('direction_invalid')
  if (!Number.isInteger(attempt.run) || attempt.run < 1) throw new RecordValidationError('run_invalid')
  if (![true, false, null].includes(attempt.valid)) throw new RecordValidationError('valid_invalid')
  if (typeof attempt.invalidReason !== 'string') throw new RecordValidationError('invalid_reason_not_string')
  if (attempt.invalidReason && !REASON_PATTERN.test(attempt.invalidReason)) {
    throw new RecordValidationError('invalid_reason_unsafe')
  }
  validateOptionalNumber(attempt.fileSizeBytes, 'file_size_invalid', Number.isSafeInteger)
  validateOptionalNumber(attempt.startMonotonic, 'start_monotonic_invalid')
  validateOptionalNumber(attempt.endMonotonic, 'end_monotonic_invalid')
  validateOptionalNumber(attempt.elapsedSeconds, 'elapsed_invalid')
  validateOptionalNumber(attempt.throughputBytesPerSecond, 'throughput_invalid')
  if (attempt.contentHash !== null && typeof attempt.contentHash !== 'string') {
    throw new RecordValidationError('content_hash_not_string')
  }
}

function validateOptionalNumber(value, code, extraCheck = () => true) {
  if (value !== null && (!Number.isFinite(value) || !extraCheck(value))) {
    throw new RecordValidationError(code)
  }
}

function deriveMetrics(attempt, location, issues) {
  const required = [
    attempt.fileSizeBytes,
    attempt.contentHash,
    attempt.startMonotonic,
    attempt.endMonotonic
  ]
  if (required.some((value) => value === null)) {
    if (attempt.valid) issues.push(issue('valid_row_incomplete', location))
    return null
  }
  if (!Number.isSafeInteger(attempt.fileSizeBytes) || attempt.fileSizeBytes < GIB) {
    if (attempt.valid) issues.push(issue('file_too_small', location))
    return null
  }
  if (!HASH_PATTERN.test(attempt.contentHash)) {
    if (attempt.valid) issues.push(issue('content_hash_invalid', location))
    return null
  }
  if (attempt.startMonotonic < 0 || attempt.endMonotonic <= attempt.startMonotonic) {
    if (attempt.valid) issues.push(issue('monotonic_interval_invalid', location))
    return null
  }

  const elapsedSeconds = roundMetric(attempt.endMonotonic - attempt.startMonotonic)
  const throughputBytesPerSecond = roundMetric(attempt.fileSizeBytes / elapsedSeconds)
  if (
    attempt.valid &&
    attempt.elapsedSeconds !== null &&
    !nearlyEqual(attempt.elapsedSeconds, elapsedSeconds)
  ) {
    issues.push(issue('elapsed_mismatch', location))
  }
  if (
    attempt.valid &&
    attempt.throughputBytesPerSecond !== null &&
    !nearlyEqual(attempt.throughputBytesPerSecond, throughputBytesPerSecond)
  ) {
    issues.push(issue('throughput_mismatch', location))
  }
  return { elapsedSeconds, throughputBytesPerSecond }
}

function validateControlledFile(validAttempts, issues) {
  const complete = validAttempts.filter((attempt) =>
    Number.isSafeInteger(attempt.fileSizeBytes) && HASH_PATTERN.test(attempt.contentHash || '')
  )
  if (complete.length < 2) return
  const expected = `${complete[0].fileSizeBytes}:${complete[0].contentHash}`
  if (complete.some((attempt) => `${attempt.fileSizeBytes}:${attempt.contentHash}` !== expected)) {
    issues.push(issue('valid_file_mismatch'))
  }
}

function evaluateDirection(direction, validAttempts, issues) {
  const values = validAttempts
    .filter((attempt) => attempt.direction === direction)
    .map((attempt) => attempt.throughputBytesPerSecond)
  if (values.length !== 3) {
    issues.push(issue('valid_sample_count', { direction }))
  }

  const bandwidthBaselineBytesPerSecond = BANDWIDTH_BASELINE_BYTES_PER_SECOND
  const hasBlockingIssue = issues.some((entry) => !entry.direction || entry.direction === direction)
  const medianThroughputBytesPerSecond = values.length === 3 ? median(values) : null
  let ratio = null
  let result = 'INCONCLUSIVE'
  if (!hasBlockingIssue) {
    ratio = roundMetric(medianThroughputBytesPerSecond / bandwidthBaselineBytesPerSecond)
    result = ratio >= GATE_RATIO ? 'PASS' : 'FAIL'
  }
  return {
    result,
    validThroughputBytesPerSecond: values,
    medianThroughputBytesPerSecond,
    bandwidthBaselineBytesPerSecond,
    ratio,
    phase5DesignEligible: result === 'FAIL'
  }
}

function baselineRecord() {
  return Object.fromEntries(DIRECTIONS.map((direction) => [
    direction,
    BANDWIDTH_BASELINE_BYTES_PER_SECOND
  ]))
}

function median(values) {
  const sorted = [...values].sort((left, right) => left - right)
  return sorted[Math.floor(sorted.length / 2)]
}

function nearlyEqual(left, right) {
  return Math.abs(left - right) <= Math.max(1e-6, Math.abs(right) * 1e-9)
}

function roundMetric(value) {
  return Number(value.toPrecision(12))
}

function issue(code, location = {}) {
  return { code, ...location }
}

function assertExactKeys(value, allowed, code) {
  const allowedSet = new Set(allowed)
  if (Object.keys(value).some((key) => !allowedSet.has(key))) {
    throw new RecordValidationError(code)
  }
  if (allowed.some((key) => !Object.hasOwn(value, key))) {
    throw new RecordValidationError(code)
  }
}

function writeJson(value) {
  process.stdout.write(`${JSON.stringify(value, null, 2)}\n`)
}

function writeCliError(code) {
  process.stderr.write(`THROUGHPUT_GATE:error code=${code}\n`)
  process.exitCode = 1
}

function runCli(args = process.argv.slice(2)) {
  if (args.length === 1 && args[0] === 'template') {
    writeJson(createTemplate())
    return
  }
  if (args.length !== 2 || args[0] !== 'evaluate') {
    writeCliError('usage')
    return
  }

  let source
  try {
    source = fs.readFileSync(args[1], 'utf8')
  } catch {
    writeCliError('record_unreadable')
    return
  }
  let record
  try {
    record = JSON.parse(source)
  } catch {
    writeCliError('record_json_invalid')
    return
  }
  try {
    writeJson(evaluateRecord(record))
  } catch (error) {
    writeCliError(error instanceof RecordValidationError ? error.code : 'record_evaluation_failed')
  }
}

if (require.main === module) runCli()

module.exports = {
  GIB,
  BANDWIDTH_BASELINE_BYTES_PER_SECOND,
  RecordValidationError,
  createTemplate,
  evaluateRecord,
  runCli
}
