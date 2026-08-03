'use strict'

const test = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const os = require('node:os')
const path = require('node:path')
const { spawnSync } = require('node:child_process')

const verifier = require('../tools/verify-endpoints')
const checker = require('../tools/check-endpoint-matrix')

function response(status, body, headers = {}) {
  return {
    status,
    ok: status >= 200 && status < 300,
    headers: { get(name) { return headers[String(name).toLowerCase()] || '' } },
    async text() { return typeof body === 'string' ? body : JSON.stringify(body) },
  }
}

test('PHASE-00 manifest is frozen, complete, and side effects are explicitly blocked', () => {
  const result = verifier.validateManifest()
  assert.equal(result.ok, true, result.errors.join('; '))
  assert.equal(verifier.MANIFEST.length, 16)
  assert.equal(new Set(verifier.MANIFEST.map((item) => item.candidateId)).size, 16)
  assert.equal(verifier.MANIFEST.filter((item) => item.effect === 'SIDE_EFFECT').every((item) => item.reconcileContract === 'UNVERIFIED_BLOCK'), true)
})

test('manifest lint rejects unknown tokens, foreign prerequisites, and target drift', () => {
  const mutated = verifier.MANIFEST.map((item) => ({ ...item }))
  mutated[0].payloadVariant = 'filters.name contains <secretToken>'
  mutated[1].prerequisite = 'T9-C9'
  mutated[2].candidateId = 'T1-C99'
  const result = verifier.validateManifest(mutated)
  assert.equal(result.ok, false)
  assert.match(result.errors.join('; '), /unknown token|prerequisite unknown|target mismatch/)
})

test('PikPak adapter validates URL before building PikPak headers and never follows redirects', async () => {
  const calls = []
  const auth = {
    hasValidAccessToken: () => true,
    buildHeaders(headers, options) {
      assert.equal(options.authorization, true)
      assert.equal(options.device, true)
      return { ...headers, Authorization: 'Bearer test-token', 'X-Device-ID': 'device-test' }
    },
  }
  const adapter = new verifier.PikPakRequestAdapter({
    auth,
    fetch: async (url, options) => {
      calls.push({ url, options })
      return response(200, { files: [{ id: 'secret-id', name: 'private-name' }] })
    },
  })
  const result = await adapter.request(verifier.MANIFEST.find((item) => item.candidateId === 'T1-C1'))
  assert.equal(result.status, 200)
  assert.equal(calls.length, 1)
  assert.match(calls[0].url, /^https:\/\/api-drive\.mypikpak\.com\/drive\/v1\/files/)
  assert.equal(calls[0].options.redirect, 'manual')
  assert.equal(calls[0].options.headers.Authorization, 'Bearer test-token')
  assert.equal(calls[0].options.headers['X-Device-ID'], 'device-test')
})

test('GitHub adapter has an isolated header set and performs one fixed request', async () => {
  const calls = []
  const adapter = new verifier.GithubRequestAdapter({
    fetch: async (url, options) => {
      calls.push({ url, options })
      return response(200, [{ id: 1, tag_name: 'v1.0.0' }], {
        'x-ratelimit-limit': '60',
        'x-ratelimit-remaining': '59',
        'x-ratelimit-reset': '123',
      })
    },
  })
  const result = await adapter.request(verifier.MANIFEST.find((item) => item.candidateId === 'T8-C1'))
  assert.equal(calls.length, 1)
  assert.equal(calls[0].url, 'https://api.github.com/repos/chuansao258-888/MyPikPak/releases')
  assert.deepEqual(calls[0].options.headers, {
    Accept: 'application/vnd.github+json',
    'User-Agent': 'MyPikPak-phase00-verifier/1.0',
  })
  assert.equal(result.headers.remaining, '59')
})

test('adapters reject non-HTTPS or cross-host targets before fetch', async () => {
  assert.throws(() => verifier.validateTargetUrl('http://api-drive.mypikpak.com/drive/v1/files', 'api-drive.mypikpak.com', '/drive/v1/files'), /HTTPS/)
  assert.throws(() => verifier.validateTargetUrl('https://api.github.com/drive/v1/files', 'api-drive.mypikpak.com', '/drive/v1/files'), /allowlisted/)
})

test('sanitizer keeps association and descriptors but never values', () => {
  const evidence = verifier.sanitizeObservation({
    candidateId: 'T1-C1',
    targetId: 'T1',
    status: 200,
    body: { files: [{ id: 'access_token=secret', name: 'C:\\Users\\secret\\private.zip' }] },
    expectedFields: ['files'],
    accountContext: 'SIGNED_IN',
  })
  const serialized = JSON.stringify(evidence)
  assert.equal(evidence.candidateId, 'T1-C1')
  assert.equal(evidence.targetId, 'T1')
  assert.equal(evidence.observation.accountContext, 'SIGNED_IN')
  assert.match(serialized, /files/)
  assert.doesNotMatch(serialized, /access_token=secret|private\.zip|C:\\Users/)
})

test('sanitizer emits nested wildcard descriptors without exposing nested values', () => {
  const evidence = verifier.sanitizeObservation({
    candidateId: 'T1-C1', targetId: 'T1', status: 200,
    body: { files: [{ id: 'nested-secret', name: 'nested-name' }] }, expectedFields: ['files'],
  })
  const fields = evidence.fields.map((item) => item.fieldPath)
  assert.ok(fields.includes('files[*].id'))
  assert.ok(fields.includes('files[*].name'))
  assert.doesNotMatch(JSON.stringify(evidence), /nested-secret|nested-name/)
})

test('unknown object keys and dynamic paths route to BLOCKED_RETRY without echoing the key', () => {
  const evidence = verifier.sanitizeObservation({
    candidateId: 'T1-C1',
    targetId: 'T1',
    status: 200,
    body: { files: [{ id: 'safe' }], 'device-id-secret': 'value' },
    expectedFields: ['files'],
  })
  assert.equal(evidence.observation.errorKind, 'SCHEMA_UNEXPECTED_PATH')
  assert.equal(verifier.classifyCandidate({ ...evidence.observation, expectedFieldsPresent: true }), 'BLOCKED_RETRY')
  assert.doesNotMatch(JSON.stringify(evidence), /device-id-secret|value/)
})

test('classification is total for deterministic, transient, and membership outcomes', () => {
  assert.equal(verifier.classifyCandidate({ status: 200, errorKind: 'NONE', expectedFieldsPresent: true }), 'SUPPORTED')
  assert.equal(verifier.classifyCandidate({ status: 403, errorKind: 'HTTP_403', expectedFieldsPresent: false, accountContext: 'MEMBERSHIP_RESTRICTED' }), 'SUPPORTED')
  assert.equal(verifier.classifyCandidate({ status: 403, errorKind: 'HTTP_403', expectedFieldsPresent: false, accountContext: 'UNKNOWN' }), 'BLOCKED_RETRY')
  assert.equal(verifier.classifyCandidate({ status: 403, errorKind: 'UNKNOWN', expectedFieldsPresent: false, accountContext: 'MEMBERSHIP_RESTRICTED' }), 'BLOCKED_RETRY')
  assert.equal(verifier.classifyCandidate({ status: 200, errorKind: 'UNKNOWN', expectedFieldsPresent: true }), 'BLOCKED_RETRY')
  assert.equal(verifier.classifyCandidate({ status: 404, errorKind: 'HTTP_404', expectedFieldsPresent: false }), 'UNSUPPORTED')
  assert.equal(verifier.classifyCandidate({ status: 429, errorKind: 'HTTP_429', expectedFieldsPresent: false }), 'BLOCKED_RETRY')
  assert.equal(verifier.classifyCandidate({ status: 200, errorKind: 'SCHEMA_UNEXPECTED_PATH', expectedFieldsPresent: true }), 'BLOCKED_RETRY')
  assert.equal(verifier.classifyCandidate({ status: 0, errorKind: 'UNKNOWN', expectedFieldsPresent: false }), 'BLOCKED_RETRY')
})

test('403 normalization requires explicit membership or region evidence', () => {
  const candidate = verifier.MANIFEST.find((item) => item.candidateId === 'T1-C1')
  const generic = verifier.normalizeResult(candidate, { status: 403, body: { error: 'forbidden' } }, null)
  assert.equal(generic.outcome, 'BLOCKED_RETRY')
  assert.equal(generic.availability, 'UNKNOWN')
  const restricted = verifier.normalizeResult(candidate, { status: 403, body: { error_code: 'membership required' } }, null)
  assert.equal(restricted.outcome, 'SUPPORTED')
  assert.equal(restricted.availability, 'RESTRICTED_BY_MEMBERSHIP')
  const regional = verifier.normalizeResult(candidate, { status: 403, body: { error_code: 'region restricted' } }, null)
  assert.equal(regional.outcome, 'SUPPORTED')
  assert.equal(regional.availability, 'RESTRICTED_BY_REGION')
})

test('target aggregation gives BLOCKED_RETRY precedence over SUPPORTED', () => {
  assert.deepEqual(verifier.aggregateTarget([
    { outcome: 'SUPPORTED', availability: 'AVAILABLE' },
    { outcome: 'BLOCKED_RETRY', availability: 'UNKNOWN' },
  ]), { outcome: 'BLOCKED_RETRY', availability: 'UNKNOWN' })
  assert.deepEqual(verifier.aggregateTarget([
    { outcome: 'UNSUPPORTED', availability: 'UNKNOWN' },
    { outcome: 'SUPPORTED', availability: 'AVAILABLE' },
  ]), { outcome: 'SUPPORTED', availability: 'AVAILABLE' })
})

test('cleanup ledger writes PENDING before CREATED atomically and preserves exact reconciliation data', () => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'phase00-ledger-'))
  const file = path.join(root, 'cleanup.json')
  try {
    const ledger = new verifier.CleanupLedger(file)
    ledger.begin('run-test')
    ledger.pending({
      operationId: 'op-test', candidateId: 'T6-C1', fixtureRef: 'FX-TORRENT',
      localHandle: 'scratch/object-1', reconcile: { kind: 'provider-id', lookupKey: 'immutable-op-key' },
    })
    assert.equal(ledger.entries()[0].state, 'PENDING')
    ledger.created('op-test', 'provider-object-1')
    const entry = ledger.entries()[0]
    assert.equal(entry.state, 'CREATED')
    assert.equal(entry.providerObjectId, 'provider-object-1')
    assert.equal(entry.localHandle, 'scratch/object-1')
  } finally {
    fs.rmSync(root, { recursive: true, force: true })
  }
})

test('cleanup ledger crash windows leave a durable exact descriptor for restart recovery', () => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'phase00-crash-'))
  const file = path.join(root, 'cleanup.json')
  const modulePath = path.join(__dirname, '..', 'tools', 'verify-endpoints.js')
  const script = [
    `const { CleanupLedger } = require(${JSON.stringify(modulePath)})`,
    `const ledger = new CleanupLedger(${JSON.stringify(file)})`,
    `ledger.begin('run-crash')`,
    `ledger.pending({ operationId: 'op-crash', candidateId: 'T6-C1', fixtureRef: 'FX-TORRENT', localHandle: 'scratch/object', reconcile: { kind: 'provider-id', lookupKey: 'immutable-key' } })`,
    `process.exit(17)`,
  ].join(';')
  try {
    const result = spawnSync(process.execPath, ['-e', script], { encoding: 'utf8' })
    assert.equal(result.status, 17)
    const ledger = new verifier.CleanupLedger(file)
    const entries = ledger.entries()
    assert.equal(entries.length, 1)
    assert.equal(entries[0].state, 'PENDING')
    assert.deepEqual(entries[0].reconcile, { kind: 'provider-id', lookupKey: 'immutable-key' })
    assert.equal(entries[0].localHandle, 'scratch/object')
  } finally {
    fs.rmSync(root, { recursive: true, force: true })
  }
})

test('cleanup ledger rejects unsafe paths, duplicate operations, and empty provider ids', () => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'phase00-ledger-invalid-'))
  try {
    const ledger = new verifier.CleanupLedger(path.join(root, 'cleanup.json'))
    ledger.begin('run-invalid')
    const base = { operationId: 'op-1', candidateId: 'T6-C1', fixtureRef: 'FX-TORRENT', reconcile: { kind: 'provider-id', lookupKey: 'immutable-key' } }
    assert.throws(() => ledger.pending({ ...base, localHandle: 'C:\\Users\\bad' }), /relative scratch/)
    assert.throws(() => ledger.pending({ ...base, localHandle: '../escape' }), /relative scratch/)
    ledger.pending({ ...base, localHandle: 'scratch/owned' })
    assert.throws(() => ledger.pending({ ...base, localHandle: 'scratch/other' }), /duplicate/)
    assert.throws(() => ledger.created('op-1', ''), /provider object id/)
  } finally { fs.rmSync(root, { recursive: true, force: true }) }
})

test('cleanup ledger recovery reconciles and removes only exact durable entries', async () => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'phase00-ledger-recover-'))
  try {
    const file = path.join(root, 'cleanup.json')
    const ledger = new verifier.CleanupLedger(file)
    ledger.begin('run-recover')
    ledger.pending({ operationId: 'op-recover', candidateId: 'T6-C1', fixtureRef: 'FX-TORRENT', localHandle: 'scratch/owned', reconcile: { kind: 'provider-id', lookupKey: 'immutable-key' } })
    const calls = []
    const result = await ledger.recover({
      reconcile: async (descriptor) => { calls.push(['reconcile', descriptor]); return { providerObjectId: 'provider-exact' } },
      cleanup: async (providerObjectId, descriptor) => { calls.push(['cleanup', providerObjectId, descriptor]) },
    })
    assert.deepEqual(result, { ok: true, cleaned: 1, unresolved: [] })
    assert.deepEqual(calls, [
      ['reconcile', { kind: 'provider-id', lookupKey: 'immutable-key' }],
      ['cleanup', 'provider-exact', { operationId: 'op-recover', candidateId: 'T6-C1', fixtureRef: 'FX-TORRENT', localHandle: 'scratch/owned' }],
    ])
    assert.equal(ledger.entries().length, 0)
    assert.equal(fs.existsSync(file), false)
  } finally { fs.rmSync(root, { recursive: true, force: true }) }
})

test('cleanup recovery can use an already recorded provider id without a second reconcile query', async () => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'phase00-ledger-created-'))
  try {
    const file = path.join(root, 'cleanup.json')
    const ledger = new verifier.CleanupLedger(file)
    ledger.begin('run-created')
    ledger.pending({ operationId: 'op-created', candidateId: 'T6-C1', fixtureRef: 'FX-TORRENT', localHandle: 'scratch/owned', reconcile: { kind: 'provider-id', lookupKey: 'immutable-key' } })
    ledger.created('op-created', 'provider-exact')
    let cleaned = 0
    const result = await ledger.recover({ cleanup: async (providerId) => { assert.equal(providerId, 'provider-exact'); cleaned += 1 } })
    assert.deepEqual(result, { ok: true, cleaned: 1, unresolved: [] })
    assert.equal(cleaned, 1)
  } finally { fs.rmSync(root, { recursive: true, force: true }) }
})

test('verifier blocks startup when an unresolved cleanup ledger exists', async () => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'phase00-ledger-startup-'))
  try {
    const file = path.join(root, 'cleanup.json')
    const ledger = new verifier.CleanupLedger(file)
    ledger.begin('run-startup')
    ledger.pending({ operationId: 'op-startup', candidateId: 'T6-C1', fixtureRef: 'FX-TORRENT', localHandle: 'scratch/owned', reconcile: { kind: 'provider-id', lookupKey: 'immutable-key' } })
    let calls = 0
    const output = []
    const code = await verifier.main(['--read-only', '--candidate', 'T8-C1'], {
      protectedRoot: root, ledgerPath: file, fetchImpl: async () => { calls += 1; return response(200, []) }, stdout: { log: (line) => output.push(line) },
    })
    assert.equal(code, 2)
    assert.equal(calls, 0)
    assert.match(output.join('\n'), /RECONCILE_UNAVAILABLE/)
  } finally { fs.rmSync(root, { recursive: true, force: true }) }
})

test('dry-run and side-effect gates recover stale cleanup before mode-specific return', async () => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'phase00-ledger-dryrun-'))
  try {
    const file = path.join(root, 'cleanup.json')
    const ledger = new verifier.CleanupLedger(file)
    ledger.begin('run-dryrun')
    ledger.pending({ operationId: 'op-dryrun', candidateId: 'T6-C1', fixtureRef: 'FX-TORRENT', localHandle: 'scratch/owned', reconcile: { kind: 'provider-id', lookupKey: 'immutable-key' } })
    const output = []
    const code = await verifier.main(['--dry-run'], { protectedRoot: root, ledgerPath: file, stdout: { log: (line) => output.push(line) } })
    assert.equal(code, 2)
    assert.match(output.join('\n'), /RECONCILE_UNAVAILABLE/)
  } finally { fs.rmSync(root, { recursive: true, force: true }) }
})

test('matrix checker validates accepted plan counts and fixture boundaries offline', () => {
  const planPath = path.join(__dirname, '..', '..', 'docs', 'plans', 'official-parity-phase00.md')
  const plan = fs.readFileSync(planPath, 'utf8')
  const matrix = fs.readFileSync(path.join(__dirname, '..', '..', 'docs', 'plans', 'official-parity-endpoints.md'), 'utf8')
  const result = checker.checkMatrix({ planText: plan, matrixText: matrix })
  assert.equal(result.ok, true, result.errors.join('; '))
  assert.equal(result.count.rows, 39)
  assert.equal(result.manifest.ok, true)
  assert.equal(result.fixtures.ok, true)
})

test('matrix checker rejects malformed targets and fixture drift', () => {
  const planPath = path.join(__dirname, '..', '..', 'docs', 'plans', 'official-parity-phase00.md')
  const plan = fs.readFileSync(planPath, 'utf8')
  const matrix = fs.readFileSync(path.join(__dirname, '..', '..', 'docs', 'plans', 'official-parity-endpoints.md'), 'utf8')
  const malformed = '| targetId | outcome | availability | candidate evidence |\n|---|---|---|---|\n| T1 | SUPPORTED | WRONG | T1-C1 |'
  const result = checker.checkMatrix({ planText: plan, matrixText: malformed })
  assert.equal(result.ok, false)
  assert.match(result.errors.join('; '), /missing matrix target|invalid availability/)
  const changed = { ...verifier.FIXTURES['FX-ZIP'], url: 'https://evil.invalid/file.zip' }
  assert.equal(checker.lintFixtures({ ...verifier.FIXTURES, 'FX-ZIP': changed }).ok, false)
  assert.equal(checker.lintObservedFixtures({ 'FX-ZIP': { ...verifier.FROZEN_FIXTURES['FX-ZIP'], bytes: 1 } }).ok, false)
  const blocked = matrix.replace('| T1 | NOT_EXECUTED | UNKNOWN | — |', '| T1 | BLOCKED_RETRY | UNKNOWN | T1-C1:BLOCKED_RETRY |')
  assert.equal(checker.lintMatrix(blocked).ok, false)
})

test('matrix checker validates sanitized observation descriptors and candidate ownership', () => {
  const template = fs.readFileSync(path.join(__dirname, '..', '..', 'docs', 'plans', 'official-parity-endpoints.md'), 'utf8')
  const valid = `${template}\n| T1-C1 | T1 | 200 | NONE | JSON_OBJECT | files | UNKNOWN | files:array:PRESENT:ONE |\n`
  const accepted = checker.lintMatrix(valid)
  assert.equal(accepted.ok, true, accepted.errors.join('; '))
  const invalid = valid.replace('files:array:PRESENT:ONE', 'files:secret:PRESENT:ONE')
  assert.equal(checker.lintMatrix(invalid).ok, false)
})

test('matrix checker CLI enforces supplied observed fixture metadata', () => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'phase00-fixture-cli-'))
  try {
    const planPath = path.join(__dirname, '..', '..', 'docs', 'plans', 'official-parity-phase00.md')
    const matrixPath = path.join(__dirname, '..', '..', 'docs', 'plans', 'official-parity-endpoints.md')
    const metadataPath = path.join(root, 'metadata.json')
    fs.writeFileSync(metadataPath, JSON.stringify({ 'FX-ZIP': { ...verifier.FROZEN_FIXTURES['FX-ZIP'], bytes: 1 } }))
    const result = spawnSync(process.execPath, [path.join(__dirname, '..', 'tools', 'check-endpoint-matrix.js'), '--plan', planPath, '--matrix', matrixPath, '--fixture-metadata', metadataPath], { encoding: 'utf8' })
    assert.notEqual(result.status, 0)
    assert.match(`${result.stdout}\n${result.stderr}`, /FX-ZIP.*bytes mismatch/)
  } finally { fs.rmSync(root, { recursive: true, force: true }) }
})

test('matrix checker rejects leaked credentials and protected manifest drift', () => {
  assert.equal(checker.scanSensitive('Authorization: Bearer real-secret-token').ok, false)
  assert.equal(checker.scanSensitive('https://mypikpak.com/s/AbC_123').ok, false)
  assert.equal(checker.scanSensitive('https://cdn.example.test/file?signature=secret').ok, false)
  assert.equal(checker.scanSensitive('{"message":"provider says no"}').ok, false)
  assert.equal(checker.scanSensitive('user_id: real-user').ok, false)
  assert.equal(checker.scanSensitive('share_code: real-share').ok, false)
  assert.equal(checker.scanSensitive('{"message":"[redacted]"}').ok, false)
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'phase00-manifest-'))
  try {
    fs.mkdirSync(path.join(root, 'services'), { recursive: true })
    fs.writeFileSync(path.join(root, 'services', 'one.js'), 'one')
    const before = checker.protectedManifest(root)
    fs.writeFileSync(path.join(root, 'services', 'one.js'), 'two')
    const after = checker.protectedManifest(root)
    const diff = checker.compareManifests(before, after)
    assert.equal(diff.ok, false)
    assert.deepEqual(diff.changed, ['services/one.js'])
  } finally {
    fs.rmSync(root, { recursive: true, force: true })
  }
})

test('verifier fails when protected product bytes change during execution', async () => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'phase00-protected-window-'))
  const protectedFile = path.join(root, 'service.js')
  fs.writeFileSync(protectedFile, 'before')
  try {
    await assert.rejects(() => verifier.main(['--read-only', '--candidate', 'T8-C1'], {
      protectedRoot: root,
      fetchImpl: async () => { fs.writeFileSync(protectedFile, 'after'); return response(200, []) },
      stdout: { log() {} },
    }), (error) => error && error.code === 'PROTECTED_MANIFEST_DRIFT')
  } finally { fs.rmSync(root, { recursive: true, force: true }) }
})

test('CLI defaults to dry-run and does not invoke fetch', async () => {
  let calls = 0
  const output = []
  const code = await verifier.main([], { fetchImpl: async () => { calls += 1 }, stdout: { log: (line) => output.push(line) } })
  assert.equal(code, 0)
  assert.equal(calls, 0)
  assert.match(output.join('\n'), /PHASE00:dry-run/)
})

test('T8 read-only request uses the isolated GitHub adapter without PikPak credentials', async () => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'phase00-t8-root-'))
  try {
    let calls = 0
    const output = []
    const code = await verifier.main(['--read-only', '--candidate', 'T8-C1'], {
      protectedRoot: root,
      fetchImpl: async () => { calls += 1; return response(200, [{ id: 'r1', tag_name: 'v1.0.0', published_at: '2026-01-01', html_url: 'https://github.com/example/release' }], { 'x-ratelimit-limit': '60', 'x-ratelimit-remaining': '59', 'x-ratelimit-reset': '123' }) },
      stdout: { log: (line) => output.push(line) },
    })
    assert.equal(code, 0)
    assert.equal(calls, 1)
    assert.match(output.join('\n'), /target=T8 outcome=SUPPORTED/)
  } finally { fs.rmSync(root, { recursive: true, force: true }) }
})

test('T8 sanitizer safely projects real release extras and requires registered fields', () => {
  const full = verifier.normalizeResult(
    verifier.MANIFEST.find((item) => item.candidateId === 'T8-C1'),
    { status: 200, body: [{ id: 'r1', tag_name: 'v1.0.0', published_at: '2026-01-01', html_url: 'https://github.com/example/release', assets: [{ name: 'secret.zip' }], author: { login: 'private' }, body: 'provider text' }, { id: 'r2', tag_name: 'v0.9.0', published_at: '2025-01-01', html_url: 'https://github.com/example/old' }], headers: { limit: '60', remaining: '59', reset: '123' } },
    null,
  )
  assert.equal(full.outcome, 'SUPPORTED')
  assert.equal(full.evidence.observation.errorKind, 'NONE')
  assert.doesNotMatch(JSON.stringify(full.evidence), /secret\.zip|provider text|private/)

  for (const body of [[{ id: 'r1', published_at: '2026-01-01', html_url: 'https://github.com/example/release' }], []]) {
    const missing = verifier.normalizeResult(
      verifier.MANIFEST.find((item) => item.candidateId === 'T8-C1'),
      { status: 200, body, headers: { limit: '60', remaining: '59', reset: '123' } },
      null,
    )
    assert.equal(missing.outcome, 'BLOCKED_RETRY')
  }
})

test('budget parser and tracker enforce request, poll, and elapsed limits', () => {
  assert.deepEqual(verifier.parseBudget('10 polls / 120s'), { requests: 0, polls: 10, seconds: 120 })
  let now = 0
  const tracker = new verifier.BudgetTracker('2 req / 10s', { clock: () => now })
  tracker.request(); tracker.request()
  assert.throws(() => tracker.request(), /budget exceeded/)
  const poller = new verifier.BudgetTracker('2 polls / 10s', { clock: () => now })
  poller.poll(); poller.poll(); assert.throws(() => poller.poll(), /budget exceeded/)
  const timer = new verifier.BudgetTracker('1 req / 1s', { clock: () => now })
  now = 1001; assert.throws(() => timer.request(), /budget exceeded/)
})

test('adapter request budget stops the request before fetch on the next call', async () => {
  const tracker = new verifier.BudgetTracker('1 req / 30s')
  const auth = { hasValidAccessToken: () => true, buildHeaders: (headers) => headers }
  let calls = 0
  const adapter = new verifier.PikPakRequestAdapter({ auth, budgetTracker: tracker, fetch: async () => { calls += 1; return response(200, { files: [] }) } })
  const candidate = verifier.MANIFEST.find((item) => item.candidateId === 'T1-C1')
  await adapter.request(candidate)
  await assert.rejects(() => adapter.request(candidate), /budget exceeded/)
  assert.equal(calls, 1)
})

test('side-effect candidate never reaches login or fetch while reconcile is unverified', async () => {
  let calls = 0
  const output = []
  const code = await verifier.main(['--read-only', '--candidate', 'T3-C3', '--allow-side-effects'], {
    fetchImpl: async () => { calls += 1 },
    stdout: { log: (line) => output.push(line) },
  })
  assert.equal(code, 2)
  assert.equal(calls, 0)
  assert.match(output.join('\n'), /UNVERIFIED_BLOCK/)
})

test('matrix renderer emits only sanitized identifiers and schema descriptors', () => {
  const evidence = verifier.sanitizeObservation({
    candidateId: 'T1-C1', targetId: 'T1', status: 200,
    body: { files: [{ id: 'real-id', name: 'real-name.zip' }] },
    expectedFields: ['files'],
  })
  const markdown = verifier.renderMatrix(
    [{ candidateId: 'T1-C1', targetId: 'T1', outcome: 'SUPPORTED', evidence }],
    new Map([['T1', { outcome: 'SUPPORTED', availability: 'AVAILABLE' }]])
  )
  assert.match(markdown, /T1-C1/)
  assert.match(markdown, /files/)
  assert.doesNotMatch(markdown, /real-id|real-name\.zip/)
})
