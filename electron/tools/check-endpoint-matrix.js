'use strict'

// Offline checker for the PHASE-00 result matrix and protected-directory
// manifest. It never makes network requests and never interprets raw provider
// responses.

const fs = require('node:fs')
const path = require('node:path')
const {
  MANIFEST, FROZEN_CANDIDATE_IDS, FIXTURES, FROZEN_FIXTURES, ERROR_KINDS, AVAILABILITIES, MATRIX_OUTCOMES,
  FIELD_REGISTRY, ALLOWED_TOKENS, validateManifest, verifyFixtureMetadata,
  protectedManifest, compareManifests,
} = require('./verify-endpoints')

const SENSITIVE_PATTERNS = [
  /Bearer\s+(?!\[redacted\])[A-Za-z0-9._~+/=-]{8,}/i,
  /\b(?:access_token|refresh_token|captcha_token|provider_token|device_id|device_code)\s*[:=]\s*(?!\[redacted\])[^\s,;}]+/i,
  /https?:\/\/(?:[^/\s]+\.)?mypikpak\.com\/s\/[A-Za-z0-9_-]+/i,
  /https?:\/\/[^\s]+[?&](?:sign|signature|expires|x-amz-credential|token)=/i,
  /"?(?:message|error_description|error_message)"?\s*:\s*"[^"]+"/i,
  /\b(?:user_id|account_id|device_id|email|phone_number)\s*[:=]\s*(?!\[redacted\])[^\s,;}]+/i,
  /\bshare(?:_code|Code)\s*[:=]\s*(?!\[redacted\])[^\s,;}]+/i,
  /[A-Za-z]:\\[^\r\n"']+/,
  /(?:\\\\|\/\/)[^\s]+\.(?:mkv|mp4|zip|torrent|jpg|png)(?:\?[^\s]*)?/i,
]

function fail(message) { return { ok: false, errors: [message] } }

function pipeCells(line) {
  return line.trim().replace(/^\|/, '').replace(/\|$/, '').split('|').map((cell) => cell.trim())
}

function acRows(markdown) {
  return String(markdown || '').split(/\r?\n/).filter((line) => /^\| AC-\d+ \|/.test(line))
}

function lintCounts(markdown) {
  const text = String(markdown || '')
  const rows = acRows(text)
  const ids = rows.map((line) => pipeCells(line)[0]).filter(Boolean)
  const unique = new Set(ids)
  const manual = rows.filter((line) => pipeCells(line).includes('MANUAL')).length
  const auto = rows.filter((line) => pipeCells(line).includes('AUTO')).length
  const errors = []
  if (rows.length !== 39) errors.push(`AC row count ${rows.length} !== 39`)
  if (unique.size !== rows.length) errors.push('AC IDs are not unique')
  if (!/共\s*39\s*条 AC，39 个唯一 ID/.test(text)) errors.push('summary count declaration mismatch')
  if (!/\*\*39 条 AC\*\*/.test(text)) errors.push('DoD count declaration mismatch')
  if (manual !== 14 || auto !== 25 || manual + auto !== rows.length) errors.push(`owner count ${manual}/${auto} mismatch`)
  return { ok: errors.length === 0, errors, rows: rows.length, unique: unique.size, manual, auto }
}

function lintManifest(manifest = MANIFEST) {
  const base = validateManifest(manifest)
  const errors = [...base.errors]
  const targets = new Set(manifest.map((item) => item.targetId))
  if (manifest.length !== FROZEN_CANDIDATE_IDS.length) errors.push(`candidate count ${manifest.length} !== frozen ${FROZEN_CANDIDATE_IDS.length}`)
  if (targets.size !== 8) errors.push(`target count ${targets.size} !== 8`)
  for (const candidate of manifest) {
    if (!FROZEN_CANDIDATE_IDS.includes(candidate.candidateId)) errors.push(`${candidate.candidateId} is not a frozen candidate`)
    if (candidate.effect === 'SIDE_EFFECT' && !/^FX-[A-Z]+$/.test(candidate.fixtureRef)) errors.push(`${candidate.candidateId} fixtureRef invalid`)
    if (candidate.reconcileContract === 'UNVERIFIED_BLOCK' && candidate.effect !== 'SIDE_EFFECT') errors.push(`${candidate.candidateId} unexpected UNVERIFIED_BLOCK`)
    if (candidate.fixtureRef && !Object.prototype.hasOwnProperty.call(FIXTURES, candidate.fixtureRef)) errors.push(`${candidate.candidateId} fixtureRef foreign key invalid`)
    for (const token of [...String(candidate.path).matchAll(/<[^>]+>/g), ...String(candidate.payloadVariant).matchAll(/<[^>]+>/g)]) {
      if (!ALLOWED_TOKENS.has(token[0])) errors.push(`${candidate.candidateId} unknown token ${token[0]}`)
    }
    if (candidate.prerequisite && !manifest.some((item) => item.candidateId === candidate.prerequisite)) errors.push(`${candidate.candidateId} prerequisite foreign key invalid`)
    if (!candidate.candidateId.startsWith(`${candidate.targetId}-`)) errors.push(`${candidate.candidateId} target foreign key invalid`)
    if (candidate.targetId === 'T8' && candidate.path !== '/repos/chuansao258-888/MyPikPak/releases') errors.push(`${candidate.candidateId} target endpoint mismatch`)
  }
  return { ok: errors.length === 0, errors }
}

function lintFixtures(fixtures = FIXTURES) {
  const errors = []
  for (const fixtureId of Object.keys(FROZEN_FIXTURES)) if (!Object.prototype.hasOwnProperty.call(fixtures, fixtureId)) errors.push(`${fixtureId} missing frozen fixture`)
  for (const [fixtureId, fixture] of Object.entries(fixtures)) {
    if (fixture.licenseClass !== 'PUBLIC_DOMAIN') errors.push(`${fixtureId} is not PUBLIC_DOMAIN`)
    if (!fixture.publicDomainEvidence) errors.push(`${fixtureId} missing publicDomainEvidence`)
    if (!Number.isSafeInteger(fixture.bytes) || fixture.bytes <= 0 || fixture.bytes > fixture.maxBytes) errors.push(`${fixtureId} byte contract invalid`)
    if (!Array.isArray(fixture.nestedPaths) || !fixture.nestedPaths.some((value) => String(value).includes('/'))) errors.push(`${fixtureId} lacks nested-directory proof`)
    if (fixture.kind === 'zip' && !/^[A-F0-9]{64}$/.test(fixture.sha256)) errors.push(`${fixtureId} SHA-256 invalid`)
    if (fixture.kind === 'torrent' && !/^[a-f0-9]{40}$/.test(fixture.infohash)) errors.push(`${fixtureId} infohash invalid`)
    if (/free|open|creative commons|cc0/i.test(String(fixture.licenseClass))) errors.push(`${fixtureId} license boundary weakened`)
    const exact = verifyFixtureMetadata(fixtureId, fixture)
    if (!exact.ok) errors.push(...exact.errors)
  }
  return { ok: errors.length === 0, errors }
}

function lintObservedFixtures(observed = {}) {
  const errors = []
  for (const [fixtureId, metadata] of Object.entries(observed || {})) {
    const result = verifyFixtureMetadata(fixtureId, metadata)
    if (!result.ok) errors.push(...result.errors)
  }
  return { ok: errors.length === 0, errors }
}

function scanSensitive(text) {
  const source = String(text || '')
  const matches = []
  for (const pattern of SENSITIVE_PATTERNS) if (pattern.test(source)) matches.push(pattern.source)
  return { ok: matches.length === 0, matches }
}

function parseTargetRows(matrixText) {
  const rows = String(matrixText || '').split(/\r?\n/).filter((line) => /^\| T[1-8] \|/.test(line))
  const seen = new Set()
  const parsed = []
  const errors = []
  for (const line of rows) {
    const cells = pipeCells(line)
    const [targetId, outcome, availability, evidence] = cells
    if (seen.has(targetId)) errors.push(`duplicate matrix target ${targetId}`)
    seen.add(targetId)
    if (!MATRIX_OUTCOMES.includes(outcome)) errors.push(`${targetId} invalid outcome`)
    if (!AVAILABILITIES.includes(availability)) errors.push(`${targetId} invalid availability`)
    if (outcome !== 'NOT_EXECUTED' && (!evidence || evidence === '—')) errors.push(`${targetId} missing candidate evidence`)
    if (evidence && evidence !== '—') {
      for (const token of evidence.split(',').map((item) => item.trim()).filter(Boolean)) {
        const match = token.match(/^(T\d+-C\d+):(SUPPORTED|UNSUPPORTED|BLOCKED_RETRY)$/)
        if (!match || !MANIFEST.some((candidate) => candidate.candidateId === match[1] && candidate.targetId === targetId)) errors.push(`${targetId} candidate evidence invalid`)
      }
    }
    parsed.push({ targetId, outcome, availability, evidence })
  }
  if (parsed.some((row) => row.outcome === 'BLOCKED_RETRY')) errors.push('AC-225 blocked target cannot be accepted')
  for (const targetId of ['T1', 'T2', 'T3', 'T4', 'T5', 'T6', 'T7', 'T8']) if (!seen.has(targetId)) errors.push(`missing matrix target ${targetId}`)
  if (rows.length !== 8) errors.push(`matrix target row count ${rows.length} !== 8`)
  return { ok: errors.length === 0, errors, rows: parsed }
}

function lintMatrix(matrixText) {
  const targetRows = parseTargetRows(matrixText)
  const errors = [...targetRows.errors]
  const lines = String(matrixText || '').split(/\r?\n/)
  const observationRows = lines.filter((line) => /^\| T\d+-C\d+ \| T[1-8] \|/.test(line))
  for (const line of observationRows) {
    const cells = pipeCells(line)
    const [candidateId, targetId, status, errorKind, bodyCategory, expected, accountContext, fields] = cells
    if (!MANIFEST.some((candidate) => candidate.candidateId === candidateId && candidate.targetId === targetId)) errors.push(`${candidateId} candidate/target mismatch`)
    if (!/^\d+$/.test(status)) errors.push(`${candidateId} invalid status`)
    if (!ERROR_KINDS.has(errorKind)) errors.push(`${candidateId} invalid errorKind`)
    if (!['EMPTY', 'JSON_ARRAY', 'JSON_OBJECT', 'TEXT', 'JSON_SCALAR'].includes(bodyCategory)) errors.push(`${candidateId} invalid bodyCategory`)
    if (!['SIGNED_IN', 'MEMBERSHIP_RESTRICTED', 'UNKNOWN'].includes(accountContext)) errors.push(`${candidateId} invalid accountContext`)
    if (expected && expected !== '—') {
      for (const field of expected.split(',').map((item) => item.trim()).filter(Boolean)) if (!(FIELD_REGISTRY[targetId] || []).includes(field)) errors.push(`${candidateId} expected field outside registry`)
    }
    if (fields && fields !== '—') {
      for (const descriptor of fields.split(',').map((item) => item.trim()).filter(Boolean)) {
        const parts = descriptor.split(':')
        const [fieldPath, type, presence, cardinality] = parts
        if (!(FIELD_REGISTRY[targetId] || []).includes(fieldPath)) errors.push(`${candidateId} field path outside registry`)
        if (!['string', 'number', 'boolean', 'object', 'array', 'null', 'undefined'].includes(type)) errors.push(`${candidateId} field type invalid`)
        if (presence !== 'PRESENT') errors.push(`${candidateId} field presence invalid`)
        if (!['ZERO', 'ONE', 'MANY'].includes(cardinality)) errors.push(`${candidateId} field cardinality invalid`)
      }
    }
    if (/[\[\]{}]/.test(expected) && !/^—|[A-Za-z0-9_.* ,]+$/.test(expected)) errors.push(`${candidateId} expected field envelope invalid`)
  }
  return { ok: errors.length === 0, errors, targets: targetRows }
}

function checkMatrix({ matrixText = '', planText = '', fixtureMetadata = {} } = {}) {
  const count = lintCounts(planText)
  const manifest = lintManifest()
  const fixtures = lintFixtures()
  const scan = scanSensitive(matrixText)
  const matrix = lintMatrix(matrixText)
  const observedFixtures = lintObservedFixtures(fixtureMetadata)
  const errors = [...count.errors, ...manifest.errors, ...fixtures.errors, ...observedFixtures.errors, ...matrix.errors]
  if (!scan.ok) errors.push(`sensitive literals: ${scan.matches.join(',')}`)
  return { ok: errors.length === 0, errors, count, manifest, fixtures, observedFixtures, matrix, scan }
}

function usage() {
  console.log('PHASE00:matrix-check --plan <path> --matrix <path> [--protected-root <dir>]')
}

function main(argv = process.argv.slice(2)) {
  if (argv.includes('--help')) { usage(); return 0 }
  const planIndex = argv.indexOf('--plan')
  const matrixIndex = argv.indexOf('--matrix')
  if (planIndex < 0 || matrixIndex < 0) { usage(); return 1 }
  const planPath = path.resolve(argv[planIndex + 1])
  const matrixPath = path.resolve(argv[matrixIndex + 1])
  const fixtureIndex = argv.indexOf('--fixture-metadata')
  const fixtureMetadata = fixtureIndex >= 0 ? JSON.parse(fs.readFileSync(path.resolve(argv[fixtureIndex + 1]), 'utf8')) : {}
  const protectedIndex = argv.indexOf('--protected-root')
  const protectedRoot = protectedIndex >= 0 ? path.resolve(argv[protectedIndex + 1]) : null
  const before = protectedRoot ? protectedManifest(protectedRoot) : null
  const result = checkMatrix({ planText: fs.readFileSync(planPath, 'utf8'), matrixText: fs.readFileSync(matrixPath, 'utf8'), fixtureMetadata })
  const after = protectedRoot ? protectedManifest(protectedRoot) : null
  if (protectedRoot) {
    const drift = compareManifests(before, after)
    if (!drift.ok) {
      console.error(`PHASE00:protected-manifest=FAIL changed=${drift.changed.length}`)
      return 1
    }
  }
  if (!result.ok) {
    console.error(`PHASE00:matrix=FAIL ${result.errors.join('; ')}`)
    return 1
  }
  console.log(`PHASE00:matrix=PASS ac=${result.count.rows} candidates=${MANIFEST.length}`)
  return 0
}

if (require.main === module) process.exitCode = main()

module.exports = {
  SENSITIVE_PATTERNS,
  acRows,
  checkMatrix,
  lintMatrix,
  parseTargetRows,
  compareManifests,
  lintCounts,
  lintFixtures,
  lintObservedFixtures,
  lintManifest,
  protectedManifest,
  scanSensitive,
}
