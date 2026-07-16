'use strict'

const test = require('node:test')
const assert = require('node:assert')
const os = require('node:os')
const path = require('node:path')
const { spawnSync } = require('node:child_process')

const {
  GIB,
  BANDWIDTH_BASELINE_BYTES_PER_SECOND,
  RecordValidationError,
  createTemplate,
  evaluateRecord
} = require('../tools/throughput-gate')

const HASH = `sha256:${'a'.repeat(64)}`
const BASELINE = 35 * 1024 ** 2

function attempt(direction, run, throughput, overrides = {}) {
  const fileSizeBytes = overrides.fileSizeBytes || 2 * GIB
  const startMonotonic = run * 10_000 + (direction === 'download' ? 1_000 : 0)
  const elapsedSeconds = fileSizeBytes / throughput
  return {
    direction,
    run,
    fileSizeBytes,
    contentHash: HASH,
    startMonotonic,
    endMonotonic: startMonotonic + elapsedSeconds,
    elapsedSeconds: null,
    throughputBytesPerSecond: null,
    valid: true,
    invalidReason: '',
    ...overrides
  }
}

function directionAttempts(direction, values) {
  return values.map((throughput, index) => attempt(direction, index + 1, throughput))
}

function record(uploadValues, downloadValues) {
  return {
    schemaVersion: 2,
    bandwidthBaselineBytesPerSecond: {
      upload: BASELINE,
      download: BASELINE
    },
    attempts: [
      ...directionAttempts('upload', uploadValues),
      ...directionAttempts('download', downloadValues)
    ]
  }
}

test('v2 template contains six project-only rows and fixed dual baselines', () => {
  const template = createTemplate()
  assert.strictEqual(BANDWIDTH_BASELINE_BYTES_PER_SECOND, BASELINE)
  assert.strictEqual(template.schemaVersion, 2)
  assert.deepStrictEqual(template.bandwidthBaselineBytesPerSecond, {
    upload: BASELINE,
    download: BASELINE
  })
  assert.strictEqual(template.attempts.length, 6)
  assert.deepStrictEqual(
    template.attempts.map(({ direction, run }) => ({ direction, run })),
    [
      { direction: 'upload', run: 1 },
      { direction: 'upload', run: 2 },
      { direction: 'upload', run: 3 },
      { direction: 'download', run: 1 },
      { direction: 'download', run: 2 },
      { direction: 'download', run: 3 }
    ]
  )
  assert.deepStrictEqual(Object.keys(template.attempts[0]), [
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
  ])
  assert.ok(template.attempts.every((row) => !Object.hasOwn(row, 'client')))
})

test('exactly eighty percent of the bandwidth baseline is PASS', () => {
  const result = evaluateRecord(record(
    [BASELINE * 0.72, BASELINE * 0.8, BASELINE * 0.88],
    [BASELINE * 0.9, BASELINE, BASELINE * 1.1]
  ))

  assert.strictEqual(result.result, 'PASS')
  assert.strictEqual(result.thresholdRatio, 0.8)
  assert.strictEqual(result.directions.upload.medianThroughputBytesPerSecond, BASELINE * 0.8)
  assert.strictEqual(result.directions.upload.bandwidthBaselineBytesPerSecond, BASELINE)
  assert.strictEqual(result.directions.upload.ratio, 0.8)
  assert.strictEqual(result.directions.upload.result, 'PASS')
  assert.strictEqual(result.directions.download.result, 'PASS')
  assert.strictEqual(result.directions.upload.phase5DesignEligible, false)
  assert.ok(result.attempts.every((row) => row.elapsedSeconds > 0))
  assert.ok(result.attempts.every((row) => row.throughputBytesPerSecond > 0))
})

test('a below-threshold direction alone is eligible for Phase 5 design', () => {
  const result = evaluateRecord(record(
    [BASELINE * 0.79, BASELINE * 0.79, BASELINE * 0.79],
    [BASELINE * 0.9, BASELINE * 0.9, BASELINE * 0.9]
  ))

  assert.strictEqual(result.result, 'FAIL')
  assert.strictEqual(result.directions.upload.result, 'FAIL')
  assert.strictEqual(result.directions.upload.phase5DesignEligible, true)
  assert.strictEqual(result.directions.download.result, 'PASS')
  assert.strictEqual(result.directions.download.phase5DesignEligible, false)
})

test('missing valid evidence is INCONCLUSIVE and cannot authorize Phase 5', () => {
  const input = record(
    [BASELINE, BASELINE, BASELINE],
    [BASELINE, BASELINE, BASELINE]
  )
  input.attempts.pop()

  const result = evaluateRecord(input)
  assert.strictEqual(result.result, 'INCONCLUSIVE')
  assert.strictEqual(result.directions.download.result, 'INCONCLUSIVE')
  assert.strictEqual(result.directions.download.medianThroughputBytesPerSecond, null)
  assert.strictEqual(result.directions.download.ratio, null)
  assert.strictEqual(result.directions.download.phase5DesignEligible, false)
  assert.ok(result.issues.some((issue) => issue.code === 'valid_sample_count'))
})

test('ordinary invalid attempts remain and replacements alone enter the median', () => {
  const input = record(
    [BASELINE, BASELINE, BASELINE],
    [BASELINE, BASELINE, BASELINE]
  )
  input.attempts.splice(3, 0, attempt('download', 4, 1, {
    valid: false,
    invalidReason: 'network_switch',
    elapsedSeconds: 999,
    throughputBytesPerSecond: 999
  }))

  const result = evaluateRecord(input)
  assert.strictEqual(result.result, 'PASS')
  assert.strictEqual(result.attempts.length, 7)
  assert.strictEqual(result.attempts[3].invalidReason, 'network_switch')
  assert.strictEqual(result.directions.download.validThroughputBytesPerSecond.length, 3)
})

test('content mismatch blocks only the affected direction and never authorizes Phase 5', () => {
  const input = record(
    [BASELINE * 0.79, BASELINE * 0.79, BASELINE * 0.79],
    [BASELINE, BASELINE, BASELINE]
  )
  input.attempts.unshift(attempt('upload', 4, BASELINE, {
    valid: false,
    invalidReason: 'content_mismatch'
  }))

  const result = evaluateRecord(input)
  assert.strictEqual(result.result, 'INCONCLUSIVE')
  assert.strictEqual(result.directions.upload.result, 'INCONCLUSIVE')
  assert.strictEqual(
    result.directions.upload.medianThroughputBytesPerSecond,
    Number((BASELINE * 0.79).toPrecision(12))
  )
  assert.strictEqual(result.directions.upload.ratio, null)
  assert.strictEqual(result.directions.upload.phase5DesignEligible, false)
  assert.strictEqual(result.directions.download.result, 'PASS')
  assert.ok(result.issues.some((issue) =>
    issue.code === 'integrity_failure' && issue.direction === 'upload'
  ))
})

test('more than three valid runs is INCONCLUSIVE without selecting samples', () => {
  const input = record(
    [BASELINE, BASELINE, BASELINE],
    [BASELINE, BASELINE, BASELINE]
  )
  input.attempts.splice(3, 0, attempt('upload', 4, BASELINE))

  const result = evaluateRecord(input)
  assert.strictEqual(result.result, 'INCONCLUSIVE')
  assert.strictEqual(result.directions.upload.result, 'INCONCLUSIVE')
  assert.strictEqual(result.directions.upload.medianThroughputBytesPerSecond, null)
  assert.strictEqual(result.directions.upload.ratio, null)
  assert.strictEqual(result.directions.upload.phase5DesignEligible, false)
  assert.ok(result.issues.some((issue) =>
    issue.code === 'valid_sample_count' && issue.direction === 'upload'
  ))
  assert.ok(!result.issues.some((issue) => issue.code === 'duplicate_run'))
})

test('mismatched valid file evidence is INCONCLUSIVE', () => {
  const input = record(
    [BASELINE, BASELINE, BASELINE],
    [BASELINE, BASELINE, BASELINE]
  )
  input.attempts[2].contentHash = `sha256:${'b'.repeat(64)}`

  const result = evaluateRecord(input)
  assert.strictEqual(result.result, 'INCONCLUSIVE')
  assert.ok(result.issues.some((issue) => issue.code === 'valid_file_mismatch'))
})

test('valid derived conflicts and duplicate direction runs are INCONCLUSIVE', () => {
  const derivedConflict = record(
    [BASELINE, BASELINE, BASELINE],
    [BASELINE, BASELINE, BASELINE]
  )
  derivedConflict.attempts[0].elapsedSeconds = 1
  derivedConflict.attempts[0].throughputBytesPerSecond = 1
  const conflictResult = evaluateRecord(derivedConflict)
  assert.strictEqual(conflictResult.directions.upload.result, 'INCONCLUSIVE')
  assert.ok(conflictResult.issues.some((issue) => issue.code === 'elapsed_mismatch'))
  assert.ok(conflictResult.issues.some((issue) => issue.code === 'throughput_mismatch'))

  const duplicateRun = record(
    [BASELINE, BASELINE, BASELINE],
    [BASELINE, BASELINE, BASELINE]
  )
  duplicateRun.attempts[1].run = 1
  const duplicateResult = evaluateRecord(duplicateRun)
  assert.strictEqual(duplicateResult.directions.upload.result, 'INCONCLUSIVE')
  assert.ok(duplicateResult.issues.some((issue) => issue.code === 'duplicate_run'))
})

test('schema v1 and edited bandwidth baselines are rejected', () => {
  assert.throws(
    () => evaluateRecord({ schemaVersion: 1, attempts: [] }),
    (error) => error instanceof RecordValidationError && error.code === 'schema_version_unsupported'
  )

  const tampered = createTemplate()
  tampered.bandwidthBaselineBytesPerSecond.upload -= 1
  assert.throws(
    () => evaluateRecord(tampered),
    (error) => error instanceof RecordValidationError && error.code === 'bandwidth_baseline_mismatch'
  )
})

test('unknown fields and unsafe invalid reasons are rejected before reporting', () => {
  const withPath = createTemplate()
  withPath.attempts[0].localPath = 'C:\\Users\\example\\fixture.bin'
  assert.throws(() => evaluateRecord(withPath), RecordValidationError)

  const unsafeReason = createTemplate()
  unsafeReason.attempts[0].valid = false
  unsafeReason.attempts[0].invalidReason = 'see_https://example.invalid/token'
  assert.throws(() => evaluateRecord(unsafeReason), RecordValidationError)
})

test('CLI emits a stable error without echoing an unreadable input path', () => {
  const missing = path.join(os.tmpdir(), `throughput-private-${process.pid}`, 'secret-record.json')
  const run = spawnSync(process.execPath, [path.join(__dirname, '..', 'tools', 'throughput-gate.js'), 'evaluate', missing], {
    encoding: 'utf8'
  })

  assert.strictEqual(run.status, 1)
  assert.match(run.stderr, /^THROUGHPUT_GATE:error code=record_unreadable\r?\n$/)
  assert.doesNotMatch(run.stderr, /throughput-private|secret-record/)
})

test('CLI template output is valid v2 JSON without environment data', () => {
  const run = spawnSync(process.execPath, [path.join(__dirname, '..', 'tools', 'throughput-gate.js'), 'template'], {
    encoding: 'utf8'
  })

  assert.strictEqual(run.status, 0)
  const output = JSON.parse(run.stdout)
  assert.strictEqual(output.schemaVersion, 2)
  assert.strictEqual(output.attempts.length, 6)
  assert.doesNotMatch(run.stdout, /Users|OneDrive|https?:\/\//i)
})
