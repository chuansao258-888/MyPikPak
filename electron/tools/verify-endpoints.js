'use strict'

// PHASE-00 endpoint verifier. This file deliberately owns its two request
// adapters: the PikPak adapter may build PikPak headers, while the GitHub
// adapter has no AuthManager dependency and never sees a PikPak header.

const fs = require('node:fs')
const path = require('node:path')
const crypto = require('node:crypto')
const os = require('node:os')
const { AuthManager } = require('../services/api/auth-manager')
const { PikPakClient } = require('../services/api/pikpak-client')
const { MemoryTokenStore } = require('../services/persistence/memory-token-store')
const { generateDeviceId } = require('../services/persistence/device-id')

const PIKPAK_HOST = 'api-drive.mypikpak.com'
const GITHUB_HOST = 'api.github.com'
const GITHUB_RELEASES_PATH = '/repos/chuansao258-888/MyPikPak/releases'
const USER_AGENT = 'MyPikPak-phase00-verifier/1.0'
const ACCOUNT_CONTEXTS = Object.freeze(['SIGNED_IN', 'MEMBERSHIP_RESTRICTED', 'UNKNOWN'])
const OUTCOMES = Object.freeze(['SUPPORTED', 'UNSUPPORTED', 'BLOCKED_RETRY'])
const MATRIX_OUTCOMES = Object.freeze([...OUTCOMES, 'NOT_EXECUTED'])
const AVAILABILITIES = Object.freeze(['AVAILABLE', 'RESTRICTED_BY_MEMBERSHIP', 'RESTRICTED_BY_REGION', 'UNKNOWN', 'NOT_EXECUTED'])
const ALLOWED_TOKENS = Object.freeze(new Set([
  '<fileId>', '<zipFileId>', '<zipHash>', '<taskId>', '<shareCode>', '<shareId>', '<folderId>', '<keyword>',
]))
const TARGET_BUDGETS = Object.freeze({
  T1: '4 req / 60s', T2: '6 req / 90s', T3: '3 req / 90s', T4: '1 req / 90s',
  T5: '12 req / 180s', T6: '2 req / 120s', T7: '1 req / 60s', T8: '1 req / 30s',
})

const MANIFEST = Object.freeze([
  row('T1-C1', 'T1', 'GET', '/drive/v1/files', 'READ_ONLY', '2 req / 30s', 'pikpak-helpers.js:145-154', 'baseline limit=100&filters={}; variant sort=name'),
  row('T1-C2', 'T1', 'GET', '/drive/v1/files', 'READ_ONLY', '2 req / 30s', 'parent AC-050 hypothesis; helper baseline pikpak-helpers.js:145-154', 'variant sort=modifiedTime + sort_direction=asc'),
  row('T2-C1', 'T2', 'GET', '/drive/v1/files', 'READ_ONLY', '2 req / 30s', 'official bundle search fields offset 1,872,171', 'filters.name contains <keyword> + limit/page_token'),
  row('T2-C2', 'T2', 'GET', '/drive/v1/files', 'READ_ONLY', '3 req / 45s', 'official bundle search fields offset 1,872,171', 'filters.kind/mime_type/platform'),
  row('T2-C3', 'T2', 'GET', '/drive/v1/files', 'READ_ONLY', '2 req / 30s', 'official bundle search fields offset 1,872,171', 'parent_id=<folderId> + entry_folder_id=<folderId>'),
  row('T3-C1', 'T3', 'GET', '/phrase/v1/content/list', 'READ_ONLY', '1 req / 30s', 'official bundle offset 1,680,881', 'type=share&phrase=<shareCode>'),
  row('T3-C2', 'T3', 'GET', '/phrase/v1/content/info/share', 'READ_ONLY', '1 req / 30s', 'official bundle offset 1,680,881', 'id=<shareId>'),
  row('T3-C3', 'T3', 'POST', '/phrase/v1/content/share', 'SIDE_EFFECT', '1 req / 60s', 'official bundle share creator offset 1,681,212', 'type=share,file_ids:[<fileId>],expiration_days:1', 'FX-ZIP', 'UNVERIFIED_BLOCK'),
  row('T4-C1', 'T4', 'PATCH', '/phrase/v1/content/share', 'SIDE_EFFECT', '1 req / 60s', 'official bundle share updater offset 1,681,212', 'type=share,share_id:<shareId>,expiration_days:0,pass_code:""', 'FX-ZIP', 'UNVERIFIED_BLOCK', 'T3-C3'),
  row('T5-C1', 'T5', 'POST', '/decompress/v1/list', 'READ_ONLY', '1 req / 60s', 'official bundle offset 1,683,043; RequestArchiveFileList schema', 'file_id:<zipFileId>,gcid:<zipHash>,path:"",password:""'),
  row('T5-C2', 'T5', 'POST', '/decompress/v1/decompress', 'SIDE_EFFECT', '1 req / 60s', 'official bundle offset 1,683,043; RequestDecompress schema', 'file_id:<zipFileId>,gcid:<zipHash>,password:"",files:[],default_parent:false', 'FX-ZIP', 'UNVERIFIED_BLOCK'),
  row('T5-C3', 'T5', 'GET', '/decompress/v1/progress', 'READ_ONLY', '10 polls / 120s', 'official bundle offset 1,683,706', 'task_id=<taskId>', '', '', 'T5-C2'),
  row('T6-C1', 'T6', 'POST', '/drive/v1/files', 'SIDE_EFFECT', '1 req / 90s', 'pikpak-helpers.js:456; official setting offset 1,401,900', 'upload_type=UPLOAD_TYPE_URL; params.from=manual; bt_subfolder_filter=smart', 'FX-TORRENT', 'UNVERIFIED_BLOCK'),
  row('T6-C2', 'T6', 'POST', '/drive/v1/files', 'SIDE_EFFECT', '1 req / 90s', 'pikpak-helpers.js:456; official filter key offset 2,091,593', 'upload_type=UPLOAD_TYPE_URL; params.from=manual; bt_subfolder_filter=close', 'FX-TORRENT', 'UNVERIFIED_BLOCK'),
  row('T7-C1', 'T7', 'GET', '/drive/v1/files/<fileId>', 'READ_ONLY', '1 req / 30s', 'official bundle drive file detail path', 'fields response allowlist'),
  row('T8-C1', 'T8', 'GET', GITHUB_RELEASES_PATH, 'READ_ONLY', 'exactly 1 req / 30s', 'origin remote + GitHub API contract', 'no auth; Accept: application/vnd.github+json'),
])

const FROZEN_CANDIDATE_IDS = Object.freeze([
  'T1-C1', 'T1-C2', 'T2-C1', 'T2-C2', 'T2-C3', 'T3-C1', 'T3-C2', 'T3-C3',
  'T4-C1', 'T5-C1', 'T5-C2', 'T5-C3', 'T6-C1', 'T6-C2', 'T7-C1', 'T8-C1',
])

function row(candidateId, targetId, method, requestPath, effect, budget, sourceEvidence, payloadVariant, fixtureRef = '', reconcileContract = '', prerequisite = '') {
  return Object.freeze({ candidateId, targetId, method, path: requestPath, effect, budget, sourceEvidence, payloadVariant, fixtureRef, reconcileContract, prerequisite })
}

const FIXTURES = Object.freeze({
  'FX-ZIP': Object.freeze({
    kind: 'zip',
    url: 'https://www.gutenberg.org/cache/epub/1342/pg1342-h.zip',
    sha256: '7F338F5D69C6E3FCB7306C25C96F3176A3AD46B3CA153EC23C3142A507A9D81A',
    bytes: 25269566,
    maxBytes: 50 * 1024 * 1024,
    licenseClass: 'PUBLIC_DOMAIN',
    publicDomainEvidence: 'https://www.gutenberg.org/ebooks/1342',
    nestedPaths: ['1342-h/images/cover.jpg'],
  }),
  'FX-TORRENT': Object.freeze({
    kind: 'torrent',
    url: 'https://archive.org/download/harpersyoungpeop56840gut/harpersyoungpeop56840gut_archive.torrent',
    infohash: '9def05f0134dba621a5ed555bea47d6b6ebe8edc',
    bytes: 6378839,
    fileCount: 32,
    maxBytes: 200 * 1024 * 1024,
    licenseClass: 'PUBLIC_DOMAIN',
    publicDomainEvidence: 'https://www.gutenberg.org/ebooks/56840',
    nestedPaths: ['56840-h/images/ill_001.jpg', '56840-h/images/ill_002.jpg'],
  }),
})

// These values are copied from the accepted PHASE-00 plan and intentionally
// remain literals: changing the manifest fixture object alone must not silently
// change the contract the checker is meant to protect.
const FROZEN_FIXTURES = Object.freeze({
  'FX-ZIP': Object.freeze({
    kind: 'zip', url: 'https://www.gutenberg.org/cache/epub/1342/pg1342-h.zip',
    sha256: '7F338F5D69C6E3FCB7306C25C96F3176A3AD46B3CA153EC23C3142A507A9D81A',
    bytes: 25269566, fileCount: undefined, nestedPaths: Object.freeze(['1342-h/images/cover.jpg']),
    licenseClass: 'PUBLIC_DOMAIN', publicDomainEvidence: 'https://www.gutenberg.org/ebooks/1342',
  }),
  'FX-TORRENT': Object.freeze({
    kind: 'torrent', url: 'https://archive.org/download/harpersyoungpeop56840gut/harpersyoungpeop56840gut_archive.torrent',
    infohash: '9def05f0134dba621a5ed555bea47d6b6ebe8edc', bytes: 6378839, fileCount: 32,
    nestedPaths: Object.freeze(['56840-h/images/ill_001.jpg', '56840-h/images/ill_002.jpg']),
    licenseClass: 'PUBLIC_DOMAIN', publicDomainEvidence: 'https://www.gutenberg.org/ebooks/56840',
  }),
})

function verifyFixtureMetadata(fixtureId, observed) {
  const expected = FROZEN_FIXTURES[fixtureId]
  if (!expected || !observed || typeof observed !== 'object') return { ok: false, errors: ['unknown fixture metadata'] }
  const errors = []
  for (const key of ['kind', 'url', 'sha256', 'infohash', 'bytes', 'fileCount', 'licenseClass', 'publicDomainEvidence']) {
    if (expected[key] !== undefined && observed[key] !== expected[key]) errors.push(`${fixtureId} ${key} mismatch`)
    if (expected[key] === undefined && observed[key] !== undefined) errors.push(`${fixtureId} unexpected ${key}`)
  }
  if (JSON.stringify(expected.nestedPaths) !== JSON.stringify(observed.nestedPaths)) errors.push(`${fixtureId} nested paths mismatch`)
  return { ok: errors.length === 0, errors }
}

// Paths are schema paths, never paths discovered from values. The registry is
// intentionally duplicated here and in the accepted plan so the checker and
// sanitizer share one narrow privacy boundary.
const FIELD_REGISTRY = Object.freeze({
  T1: Object.freeze(['files', 'files[*].id', 'files[*].name', 'files[*].kind', 'files[*].mime_type', 'next_page_token', 'page_token', 'total', 'error_code']),
  T2: Object.freeze(['files', 'files[*].id', 'files[*].name', 'files[*].kind', 'files[*].mime_type', 'next_page_token', 'page_token', 'total', 'error_code']),
  T3: Object.freeze(['share_id', 'share_code', 'file_ids', 'expiration_days', 'pass_code', 'status', 'error_code']),
  T4: Object.freeze(['share_id', 'share_code', 'file_ids', 'expiration_days', 'pass_code', 'status', 'error_code']),
  T5: Object.freeze(['entries', 'entries[*].path', 'entries[*].kind', 'task_id', 'state', 'percent', 'error_code', 'error']),
  T6: Object.freeze(['file_id', 'task_id', 'state', 'params', 'from', 'bt_subfolder_filter', 'error_code']),
  T7: Object.freeze(['id', 'name', 'size', 'mime_type', 'kind', 'parent_id', 'created_time', 'modified_time', 'source', 'error_code']),
  T8: Object.freeze(['status', 'headers.x_ratelimit_limit', 'headers.x_ratelimit_remaining', 'headers.x_ratelimit_reset', '[*].id', '[*].tag_name', '[*].published_at', '[*].html_url']),
})

const EXPECTED_FIELDS = Object.freeze({
  'T1-C1': ['files'], 'T1-C2': ['files'],
  'T2-C1': ['files'], 'T2-C2': ['files'], 'T2-C3': ['files'],
  'T3-C1': ['share_id', 'share_code'], 'T3-C2': ['share_id'],
  'T3-C3': ['share_id', 'share_code'], 'T4-C1': ['status'],
  'T5-C1': ['entries'], 'T5-C2': ['task_id'], 'T5-C3': ['state'],
  'T6-C1': ['task_id', 'file_id'], 'T6-C2': ['task_id', 'file_id'],
  'T7-C1': ['id'], 'T8-C1': ['[*].tag_name', '[*].html_url'],
})

const ERROR_KINDS = new Set([
  'NONE', 'HTTP_400', 'HTTP_401', 'HTTP_403', 'HTTP_404', 'HTTP_405',
  'HTTP_409', 'HTTP_422', 'HTTP_429', 'HTTP_5XX', 'NETWORK', 'DNS',
  'TIMEOUT', 'CAPTCHA', 'MALFORMED_RESPONSE', 'SCHEMA_UNEXPECTED_PATH',
  'REDIRECT_REJECTED', 'RECONCILE_UNAVAILABLE', 'UNKNOWN',
])

function parseBudget(value) {
  const text = String(value || '')
  const requests = text.match(/(\d+)\s*req(?:uests?)?/i)
  const polls = text.match(/(\d+)\s*polls?/i)
  const seconds = text.match(/(\d+)\s*s(?:ec(?:onds?)?)?/i)
  const result = {
    requests: requests ? Number(requests[1]) : 0,
    polls: polls ? Number(polls[1]) : 0,
    seconds: seconds ? Number(seconds[1]) : 0,
  }
  if (!result.requests && !result.polls) throw endpointError('budget must contain a request or poll limit', 'MANIFEST_INVALID')
  if (!result.seconds || result.seconds <= 0) throw endpointError('budget must contain a positive duration', 'MANIFEST_INVALID')
  return Object.freeze(result)
}

class BudgetTracker {
  constructor(budget, { clock = () => Date.now(), targetId = '' } = {}) {
    this.budget = typeof budget === 'string' ? parseBudget(budget) : budget
    this.clock = clock
    this.targetId = targetId
    this.startedAt = this.clock()
    this.requests = 0
    this.polls = 0
  }

  _check() {
    if (this.clock() - this.startedAt > this.budget.seconds * 1000) throw endpointError('budget exceeded', 'BUDGET_EXCEEDED')
    if (this.budget.requests && this.requests > this.budget.requests) throw endpointError('request budget exceeded', 'BUDGET_EXCEEDED')
    if (this.budget.polls && this.polls > this.budget.polls) throw endpointError('poll budget exceeded', 'BUDGET_EXCEEDED')
  }

  request() { this.requests += 1; this._check(); return this.requests }
  poll() { this.polls += 1; this._check(); return this.polls }
  elapsed() { this._check(); return this.clock() - this.startedAt }
}

class TargetBudgetTracker extends BudgetTracker {
  constructor(targetId, options = {}) {
    super(TARGET_BUDGETS[targetId] || '1 req / 30s', { ...options, targetId })
    this.targetId = targetId
  }
}

class CombinedBudgetTracker {
  constructor(trackers = []) { this.trackers = trackers.filter(Boolean) }
  request() { for (const tracker of this.trackers) tracker.request() }
  poll() { for (const tracker of this.trackers) tracker.poll() }
  elapsed() { return Math.max(0, ...this.trackers.map((tracker) => tracker.elapsed())) }
}

function tokensIn(text) {
  return [...String(text || '').matchAll(/<[^>]+>/g)].map((match) => match[0])
}

function validateManifest(manifest = MANIFEST) {
  const errors = []
  const ids = new Set()
  const candidateById = new Map()
  if (manifest.length !== FROZEN_CANDIDATE_IDS.length) errors.push(`candidate count ${manifest.length} !== frozen ${FROZEN_CANDIDATE_IDS.length}`)
  for (const candidate of manifest) {
    if (!candidate || !/^T[1-8]-C\d+$/.test(candidate.candidateId)) errors.push('invalid candidateId')
    if (!candidate) continue
    if (ids.has(candidate.candidateId)) errors.push(`duplicate candidateId ${candidate.candidateId}`)
    ids.add(candidate.candidateId)
    if (!FROZEN_CANDIDATE_IDS.includes(candidate.candidateId)) errors.push(`${candidate.candidateId} is not a frozen candidate`)
    candidateById.set(candidate.candidateId, candidate)
    for (const key of ['targetId', 'method', 'path', 'effect', 'budget', 'sourceEvidence', 'payloadVariant']) {
      if (!candidate[key]) errors.push(`${candidate.candidateId} missing ${key}`)
    }
    if (!/^T[1-8]$/.test(candidate.targetId)) errors.push(`${candidate.candidateId} invalid targetId`)
    if (candidate.candidateId && candidate.targetId && !candidate.candidateId.startsWith(`${candidate.targetId}-`)) errors.push(`${candidate.candidateId} target mismatch`)
    if (!['READ_ONLY', 'SIDE_EFFECT'].includes(candidate.effect)) errors.push(`${candidate.candidateId} invalid effect`)
    try { parseBudget(candidate.budget) } catch { errors.push(`${candidate.candidateId} invalid budget`) }
    const tokens = [...tokensIn(candidate.path), ...tokensIn(candidate.payloadVariant)]
    for (const token of tokens) if (!ALLOWED_TOKENS.has(token)) errors.push(`${candidate.candidateId} unknown token`)
    if (candidate.fixtureRef && !Object.prototype.hasOwnProperty.call(FIXTURES, candidate.fixtureRef)) errors.push(`${candidate.candidateId} fixtureRef unknown`)
    if (candidate.effect === 'SIDE_EFFECT' && (!candidate.fixtureRef || !candidate.reconcileContract)) {
      errors.push(`${candidate.candidateId} missing side-effect contract`)
    }
    if (candidate.reconcileContract && candidate.reconcileContract !== 'UNVERIFIED_BLOCK') {
      errors.push(`${candidate.candidateId} has unapproved reconcile placeholder`)
    }
    if (candidate.effect === 'SIDE_EFFECT' && candidate.reconcileContract !== 'UNVERIFIED_BLOCK') errors.push(`${candidate.candidateId} side-effect must be blocked`)
    if (candidate.prerequisite && !candidateById.has(candidate.prerequisite) && !manifest.some((item) => item && item.candidateId === candidate.prerequisite)) errors.push(`${candidate.candidateId} prerequisite unknown`)
    if (/\b(?:TODO|TBD|FIXME)\b/i.test(JSON.stringify(candidate))) errors.push(`${candidate.candidateId} contains placeholder`)
    if (candidate.targetId === 'T8' && candidate.path !== GITHUB_RELEASES_PATH) errors.push(`${candidate.candidateId} target path mismatch`)
    if (candidate.targetId !== 'T8' && candidate.path.startsWith('https://api.github.com')) errors.push(`${candidate.candidateId} foreign target host`)
  }
  for (const index of [1, 2, 3, 4, 5, 6, 7, 8]) {
    if (!manifest.some((candidate) => candidate && candidate.targetId === `T${index}`)) errors.push(`missing target T${index}`)
  }
  return { ok: errors.length === 0, errors }
}

function validateTargetUrl(url, host, requestPath) {
  let parsed
  try { parsed = new URL(url) } catch { throw endpointError('invalid target URL', 'INVALID_TARGET') }
  if (parsed.protocol !== 'https:') throw endpointError('target URL must use HTTPS', 'INVALID_TARGET')
  if (parsed.hostname !== host) throw endpointError('target host is not allowlisted', 'INVALID_TARGET')
  if (requestPath && parsed.pathname !== requestPath && !requestPath.includes('<fileId>')) {
    throw endpointError('target path is not allowlisted', 'INVALID_TARGET')
  }
  if (host === GITHUB_HOST && parsed.pathname !== GITHUB_RELEASES_PATH) {
    throw endpointError('GitHub path is not allowlisted', 'INVALID_TARGET')
  }
  return parsed
}

function endpointError(message, code, status = 0) {
  const error = new Error(message)
  error.code = code
  error.status = status
  return error
}

function composeSignal(parent, deadlineMs) {
  const controller = new AbortController()
  let timer = null
  const abort = () => controller.abort()
  if (parent) {
    if (parent.aborted) controller.abort()
    else parent.addEventListener('abort', abort, { once: true })
  }
  if (Number.isFinite(deadlineMs) && deadlineMs > 0) timer = setTimeout(abort, deadlineMs)
  return { signal: controller.signal, cleanup: () => { if (timer) clearTimeout(timer); if (parent) parent.removeEventListener('abort', abort) } }
}

function parseBody(raw) {
  if (!raw) return null
  try { return JSON.parse(raw) } catch { return null }
}

function headerGet(headers, name) {
  if (!headers || typeof headers.get !== 'function') return ''
  return String(headers.get(name) || '')
}

class PikPakRequestAdapter {
  constructor({ auth, fetch = globalThis.fetch, budgetTracker = null } = {}) {
    this.auth = auth || null
    this.fetch = fetch
    this.budgetTracker = budgetTracker
  }

  async request(candidate, { query = {}, body, authenticated = true, signal, budgetTracker = this.budgetTracker } = {}) {
    if (!candidate || candidate.targetId === 'T8') throw endpointError('PikPak adapter received non-PikPak candidate', 'INVALID_TARGET')
    const requestPath = candidate.path.replace(/<fileId>/g, encodeURIComponent(String(query.fileId || '')))
    if (requestPath.includes('<')) throw endpointError('missing typed path substitution', 'INVALID_TARGET')
    const url = new URL(`https://${PIKPAK_HOST}${requestPath}`)
    for (const [key, value] of Object.entries(query)) {
      if (key === 'fileId') continue
      if (value !== undefined && value !== null && value !== '') url.searchParams.set(key, String(value))
    }
    validateTargetUrl(url.href, PIKPAK_HOST, requestPath)
    if (typeof this.fetch !== 'function') throw endpointError('network transport unavailable', 'NETWORK')
    if (budgetTracker) budgetTracker.request()
    if (authenticated && this.auth && typeof this.auth.hasValidAccessToken === 'function' && !this.auth.hasValidAccessToken()) {
      await this.auth.refresh()
    }
    const composed = composeSignal(signal, deadlineFor(candidate))
    try {
      const baseHeaders = { Accept: 'application/json' }
      if (body !== undefined) baseHeaders['Content-Type'] = 'application/json'
      // Only this adapter calls AuthManager.buildHeaders, and the URL was
      // allowlist-validated before it is called.
      const headers = this.auth
        ? this.auth.buildHeaders(baseHeaders, { authorization: authenticated, device: true, captcha: false })
        : baseHeaders
      const response = await this.fetch(url.href, {
        method: candidate.method,
        headers,
        body: body === undefined ? undefined : JSON.stringify(body),
        signal: composed.signal,
        redirect: 'manual',
      })
      const raw = await response.text()
      return { status: Number(response.status) || 0, headers: response.headers, raw, body: parseBody(raw) }
    } catch (error) {
      if (composed.signal.aborted) throw endpointError('request deadline exceeded', 'TIMEOUT')
      throw endpointError(error && error.code === 'ENOTFOUND' ? 'DNS lookup failed' : 'network request failed', error && error.code === 'ENOTFOUND' ? 'DNS' : 'NETWORK')
    } finally {
      composed.cleanup()
    }
  }
}

class GithubRequestAdapter {
  constructor({ fetch = globalThis.fetch, budgetTracker = null } = {}) { this.fetch = fetch; this.budgetTracker = budgetTracker }

  async request(candidate, { signal, budgetTracker = this.budgetTracker } = {}) {
    if (!candidate || candidate.targetId !== 'T8' || candidate.path !== GITHUB_RELEASES_PATH) {
      throw endpointError('GitHub adapter received a non-fixed candidate', 'INVALID_TARGET')
    }
    const url = `https://${GITHUB_HOST}${GITHUB_RELEASES_PATH}`
    validateTargetUrl(url, GITHUB_HOST, GITHUB_RELEASES_PATH)
    if (typeof this.fetch !== 'function') throw endpointError('network transport unavailable', 'NETWORK')
    if (budgetTracker) budgetTracker.request()
    const composed = composeSignal(signal, deadlineFor(candidate))
    try {
      const response = await this.fetch(url, {
        method: 'GET',
        headers: { Accept: 'application/vnd.github+json', 'User-Agent': USER_AGENT },
        signal: composed.signal,
        redirect: 'manual',
      })
      const raw = await response.text()
      return {
        status: Number(response.status) || 0,
        headers: {
          limit: headerGet(response.headers, 'x-ratelimit-limit'),
          remaining: headerGet(response.headers, 'x-ratelimit-remaining'),
          reset: headerGet(response.headers, 'x-ratelimit-reset'),
        },
        raw,
        body: parseBody(raw),
      }
    } catch (error) {
      if (composed.signal.aborted) throw endpointError('request deadline exceeded', 'TIMEOUT')
      throw endpointError(error && error.code === 'ENOTFOUND' ? 'DNS lookup failed' : 'network request failed', error && error.code === 'ENOTFOUND' ? 'DNS' : 'NETWORK')
    } finally {
      composed.cleanup()
    }
  }
}

function deadlineFor(candidate) {
  try { return parseBudget(candidate && candidate.budget).seconds * 1000 } catch { return 30000 }
}

function protectedManifest(root, { exclude = ['native/mpv-addon/build', 'node_modules', '.git', 'dist'] } = {}) {
  const base = path.resolve(root)
  const excluded = exclude.map((item) => item.replace(/\\/g, '/').replace(/\/$/, ''))
  const result = {}
  function walk(current) {
    let entries
    try { entries = fs.readdirSync(current, { withFileTypes: true }) } catch { return }
    for (const entry of entries) {
      const absolute = path.join(current, entry.name)
      const relative = path.relative(base, absolute).split(path.sep).join('/')
      if (excluded.some((prefix) => relative === prefix || relative.startsWith(`${prefix}/`))) continue
      if (entry.isDirectory()) walk(absolute)
      else if (entry.isFile()) result[relative] = crypto.createHash('sha256').update(fs.readFileSync(absolute)).digest('hex')
    }
  }
  walk(base)
  return result
}

function compareManifests(before, after) {
  const left = before || {}
  const right = after || {}
  const paths = new Set([...Object.keys(left), ...Object.keys(right)])
  const changed = []
  for (const relative of paths) if (left[relative] !== right[relative]) changed.push(relative)
  return { ok: changed.length === 0, changed: changed.sort() }
}

function classifyError(status, errorKind, expectedFieldsPresent = true, accountContext = 'UNKNOWN') {
  const transient = new Set(['CAPTCHA', 'TIMEOUT', 'NETWORK', 'DNS', 'MALFORMED_RESPONSE', 'SCHEMA_UNEXPECTED_PATH', 'RECONCILE_UNAVAILABLE', 'UNKNOWN', 'BUDGET_EXCEEDED'])
  if (transient.has(errorKind)) return 'BLOCKED_RETRY'
  if (status >= 500 || status === 429) return errorKind === `HTTP_${status >= 500 ? '5XX' : status}` ? 'BLOCKED_RETRY' : 'BLOCKED_RETRY'
  if (status === 403) {
    return errorKind === 'HTTP_403' && accountContext === 'MEMBERSHIP_RESTRICTED' ? 'SUPPORTED' : 'BLOCKED_RETRY'
  }
  if (status >= 200 && status < 300) {
    return errorKind === 'NONE' && expectedFieldsPresent ? 'SUPPORTED' : 'BLOCKED_RETRY'
  }
  const deterministic = new Set([400, 401, 404, 405, 409, 422])
  if (deterministic.has(status) && errorKind === `HTTP_${status}`) return 'UNSUPPORTED'
  return 'BLOCKED_RETRY'
}

function classifyCandidate(observation) {
  const normalized = observation && typeof observation === 'object' ? observation : {}
  const status = Number(normalized.status) || 0
  const errorKind = String(normalized.errorKind || 'UNKNOWN')
  return classifyError(status, errorKind, normalized.expectedFieldsPresent !== false, normalized.accountContext)
}

function aggregateTarget(candidateOutcomes) {
  const values = Array.isArray(candidateOutcomes) ? candidateOutcomes : []
  if (!values.length) return { outcome: 'BLOCKED_RETRY', availability: 'UNKNOWN' }
  if (values.some((value) => value && value.outcome === 'BLOCKED_RETRY')) {
    return { outcome: 'BLOCKED_RETRY', availability: values.some((value) => value && value.availability === 'RESTRICTED_BY_MEMBERSHIP') ? 'RESTRICTED_BY_MEMBERSHIP' : 'UNKNOWN' }
  }
  if (values.some((value) => value && value.outcome === 'SUPPORTED')) {
    const restricted = values.find((value) => value && String(value.availability || '').startsWith('RESTRICTED_'))
    return { outcome: 'SUPPORTED', availability: restricted ? restricted.availability : 'AVAILABLE' }
  }
  return { outcome: 'UNSUPPORTED', availability: 'UNKNOWN' }
}

function observedPaths(value, prefix = '') {
  if (Array.isArray(value)) {
    if (!value.length) return prefix ? [prefix] : []
    return value.flatMap((item) => observedPaths(item, prefix ? `${prefix}[*]` : '[*]'))
  }
  if (!value || typeof value !== 'object') return prefix ? [prefix] : []
  const keys = Object.keys(value)
  if (!keys.length) return prefix ? [prefix] : []
  return keys.flatMap((key) => observedPaths(value[key], prefix ? `${prefix}.${key}` : key))
}

function typeName(value) {
  if (Array.isArray(value)) return 'array'
  if (value === null) return 'null'
  return typeof value
}

function cardinality(value) {
  if (Array.isArray(value)) return value.length === 0 ? 'ZERO' : value.length === 1 ? 'ONE' : 'MANY'
  return value === undefined || value === null ? 'ZERO' : 'ONE'
}

function valuesAtPath(value, segments) {
  if (!segments.length) return [value]
  const [segment, ...rest] = segments
  if (segment === '[*]') {
    if (!Array.isArray(value)) return []
    return value.flatMap((item) => valuesAtPath(item, rest))
  }
  if (segment.endsWith('[*]')) {
    const key = segment.slice(0, -3)
    if (!value || typeof value !== 'object' || !Object.prototype.hasOwnProperty.call(value, key) || !Array.isArray(value[key])) return []
    return value[key].flatMap((item) => valuesAtPath(item, rest))
  }
  if (!value || typeof value !== 'object' || !Object.prototype.hasOwnProperty.call(value, segment)) return []
  return valuesAtPath(value[segment], rest)
}

function sanitizerRegistry(targetId) {
  return new Set(FIELD_REGISTRY[targetId] || [])
}

function projectT8Body(body) {
  if (!Array.isArray(body)) return []
  return body.map((item) => {
    if (!item || typeof item !== 'object' || Array.isArray(item)) return {}
    const projected = {}
    for (const key of ['id', 'tag_name', 'published_at', 'html_url']) {
      if (Object.prototype.hasOwnProperty.call(item, key)) projected[key] = item[key]
    }
    return projected
  })
}

function sanitizeObservation({ candidateId, targetId, status = 0, errorKind = 'NONE', body = null, headers = null, accountContext = 'UNKNOWN', expectedFields = [] } = {}) {
  const registry = sanitizerRegistry(targetId)
  const safeContext = ACCOUNT_CONTEXTS.includes(accountContext) ? accountContext : 'UNKNOWN'
  const parsedStatus = Number.isInteger(Number(status)) && Number(status) >= 0 ? Number(status) : 0
  let actual = body
  if (targetId === 'T8') {
    actual = projectT8Body(body)
    Object.defineProperty(actual, 'headers', {
      value: { x_ratelimit_limit: headers && headers.limit, x_ratelimit_remaining: headers && headers.remaining, x_ratelimit_reset: headers && headers.reset },
      enumerable: false,
      configurable: false,
      writable: false,
    })
  }
  const paths = observedPaths(actual)
  // Empty responses are valid for status-only/error observations. Any path
  // that is present must be statically registered; the path itself is never
  // copied into an error message.
  const unknown = paths.some((candidatePath) => {
    return !registry.has(candidatePath)
  })
  const finalError = unknown ? 'SCHEMA_UNEXPECTED_PATH' : (ERROR_KINDS.has(errorKind) ? errorKind : 'UNKNOWN')
  const fields = []
  for (const fieldPath of registry) {
    const values = valuesAtPath(actual, fieldPath.split('.'))
    if (!values.length) continue
    fields.push({ fieldPath, type: typeName(values[0]), presence: 'PRESENT', cardinalityBucket: values.length > 1 ? 'MANY' : cardinality(values[0]) })
  }
  const expected = expectedFields.filter((field) => registry.has(field) && fields.some((item) => item.fieldPath === field))
  const observation = {
    status: parsedStatus,
    errorKind: finalError,
    bodyCategory: bodyCategory(body),
    expectedFieldsPresent: expected,
    accountContext: safeContext,
  }
  return Object.freeze({ candidateId: String(candidateId || ''), targetId: String(targetId || ''), observation, fields: Object.freeze(fields) })
}

function bodyCategory(body) {
  if (body === null || body === undefined) return 'EMPTY'
  if (Array.isArray(body)) return 'JSON_ARRAY'
  if (typeof body === 'object') return 'JSON_OBJECT'
  return typeof body === 'string' ? 'TEXT' : 'JSON_SCALAR'
}

function normalizeResult(candidate, response, error) {
  const status = response ? response.status : Number(error && error.status) || 0
  const errorKind = error ? (ERROR_KINDS.has(error.code) ? error.code : 'UNKNOWN') : (status >= 200 && status < 300 ? 'NONE' : `HTTP_${status}`)
  const restriction = status === 403 ? restrictionKind(response && response.body) : ''
  const accountContext = restriction ? 'MEMBERSHIP_RESTRICTED' : 'UNKNOWN'
  const evidence = sanitizeObservation({
    candidateId: candidate.candidateId,
    targetId: candidate.targetId,
    status,
    errorKind,
    body: response && response.body,
    headers: candidate.targetId === 'T8' && response ? response.headers : null,
    accountContext,
    expectedFields: EXPECTED_FIELDS[candidate.candidateId] || [],
  })
  const expectedComplete = (EXPECTED_FIELDS[candidate.candidateId] || []).every((field) => evidence.observation.expectedFieldsPresent.includes(field))
  const outcome = classifyCandidate({ ...evidence.observation, expectedFieldsPresent: expectedComplete && evidence.observation.errorKind !== 'SCHEMA_UNEXPECTED_PATH' })
  const availability = restriction === 'REGION' ? 'RESTRICTED_BY_REGION' : accountContext === 'MEMBERSHIP_RESTRICTED' ? 'RESTRICTED_BY_MEMBERSHIP' : outcome === 'SUPPORTED' ? 'AVAILABLE' : 'UNKNOWN'
  return { candidateId: candidate.candidateId, targetId: candidate.targetId, evidence, outcome, availability }
}

function restrictionKind(body) {
  const text = body && typeof body === 'object' ? JSON.stringify(body) : ''
  if (/region|country|geo(?:graphical)?/i.test(text)) return 'REGION'
  if (/membership|premium|vip|subscription|quota/i.test(text)) return 'MEMBERSHIP'
  return ''
}

function sanitizePublicError(error) {
  return { code: String(error && error.code || 'UNKNOWN'), status: Number(error && error.status) || 0 }
}

function renderMatrix(outcomes = [], targetOutcomes = new Map()) {
  const lines = [
    '# PHASE-00 Endpoint Evidence Matrix',
    '',
    'Generated from sanitized value-free observations. Raw responses and sensitive values are never written.',
    '',
    '| targetId | outcome | availability | candidate evidence |',
    '|---|---|---|---|',
  ]
  for (const targetId of [...targetOutcomes.keys()].sort()) {
    const result = targetOutcomes.get(targetId) || { outcome: 'BLOCKED_RETRY', availability: 'UNKNOWN' }
    const candidateEvidence = outcomes
      .filter((item) => item.targetId === targetId)
      .map((item) => `${item.candidateId}:${item.outcome}`)
      .join(', ') || '—'
    lines.push(`| ${targetId} | ${result.outcome} | ${result.availability} | ${candidateEvidence} |`)
  }
  lines.push('', '## Sanitized observations', '', '| candidateId | targetId | status | errorKind | bodyCategory | expectedFieldsPresent | accountContext | fields |', '|---|---|---:|---|---|---|---|---|')
  for (const item of outcomes) {
    const observation = item.evidence && item.evidence.observation
    if (!observation) continue
    const fields = (item.evidence.fields || []).map((field) => `${field.fieldPath}:${field.type}:${field.presence}:${field.cardinalityBucket}`).join(', ') || '—'
    lines.push(`| ${item.candidateId} | ${item.targetId} | ${observation.status} | ${observation.errorKind} | ${observation.bodyCategory} | ${(observation.expectedFieldsPresent || []).join(', ') || '—'} | ${observation.accountContext} | ${fields} |`)
  }
  return `${lines.join('\n')}\n`
}

function writeMatrix(filePath, markdown) {
  const destination = path.resolve(filePath)
  const temporary = `${destination}.${process.pid}.tmp`
  fs.mkdirSync(path.dirname(destination), { recursive: true })
  fs.writeFileSync(temporary, String(markdown), 'utf8')
  fs.renameSync(temporary, destination)
}

class CleanupLedger {
  constructor(filePath, { fsImpl = fs } = {}) {
    this.filePath = path.resolve(filePath)
    this.fs = fsImpl
  }

  _read() {
    try { return JSON.parse(this.fs.readFileSync(this.filePath, 'utf8')) } catch (error) {
      if (error && error.code === 'ENOENT') return { runId: '', createdAt: '', objects: [] }
      throw endpointError('cleanup ledger is unreadable', 'LEDGER_INVALID')
    }
  }

  _write(value) {
    const directory = path.dirname(this.filePath)
    this.fs.mkdirSync(directory, { recursive: true })
    const temp = `${this.filePath}.${process.pid}.tmp`
    this.fs.writeFileSync(temp, JSON.stringify(value, null, 2), 'utf8')
    this.fs.renameSync(temp, this.filePath)
  }

  exists() {
    try { return this.fs.existsSync(this.filePath) } catch { return false }
  }

  _validateEntry(entry) {
    if (!entry || typeof entry !== 'object' || !entry.operationId || !entry.candidateId || !entry.fixtureRef || !entry.localHandle || !entry.reconcile) {
      throw endpointError('incomplete cleanup ledger entry', 'LEDGER_INVALID')
    }
    if (!Object.prototype.hasOwnProperty.call(FIXTURES, entry.fixtureRef)) throw endpointError('unknown cleanup fixture', 'LEDGER_INVALID')
    if (!MANIFEST.some((candidate) => candidate.candidateId === entry.candidateId)) throw endpointError('unknown cleanup candidate', 'LEDGER_INVALID')
    const localHandle = String(entry.localHandle)
    if (!localHandle || localHandle.startsWith('/') || localHandle.startsWith('\\') || /^[A-Za-z]:[\\/]/.test(localHandle) || /(?:^|[\\/])\.\.?(?:[\\/]|$)/.test(localHandle) || localHandle.includes('://')) {
      throw endpointError('cleanup localHandle must be relative scratch path', 'LEDGER_INVALID')
    }
    if (!entry.reconcile || typeof entry.reconcile !== 'object' || !entry.reconcile.lookupKey || !entry.reconcile.kind) throw endpointError('reconcile descriptor is incomplete', 'LEDGER_INVALID')
    const lookupKey = String(entry.reconcile.lookupKey)
    if (!lookupKey || lookupKey.includes('/') || lookupKey.includes('\\') || lookupKey.includes('://') || /(?:bearer|token|password|secret|device|email|phone)/i.test(lookupKey)) throw endpointError('reconcile lookupKey is unsafe', 'LEDGER_INVALID')
  }

  begin(runId = crypto.randomUUID()) {
    const current = this._read()
    current.runId = runId
    current.createdAt = new Date().toISOString()
    if (!Array.isArray(current.objects)) current.objects = []
    this._write(current)
    return runId
  }

  pending(entry) {
    this._validateEntry(entry)
    const current = this._read()
    if (current.objects.some((item) => item && item.operationId === entry.operationId)) throw endpointError('duplicate cleanup operationId', 'LEDGER_INVALID')
    current.objects.push({ ...entry, state: 'PENDING' })
    this._write(current)
  }

  created(operationId, providerObjectId) {
    const current = this._read()
    const matches = current.objects.filter((entry) => entry.operationId === operationId)
    const item = matches.length === 1 ? matches[0] : null
    if (!item) throw endpointError('ledger operation not found', 'LEDGER_INVALID')
    if (!String(providerObjectId || '').trim()) throw endpointError('provider object id is required', 'LEDGER_INVALID')
    item.state = 'CREATED'
    item.providerObjectId = String(providerObjectId).trim()
    this._write(current)
  }

  entries() { return this._read().objects.filter(Boolean) }

  remove(operationId) {
    const current = this._read()
    const before = current.objects.length
    current.objects = current.objects.filter((entry) => entry.operationId !== operationId)
    if (current.objects.length !== before) {
      if (current.objects.length === 0) this.clear()
      else this._write(current)
    }
    return before !== current.objects.length
  }

  async recover({ reconcile, cleanup } = {}) {
    if (!this.exists()) return { ok: true, cleaned: 0, unresolved: [] }
    if (typeof cleanup !== 'function') return { ok: false, cleaned: 0, unresolved: ['RECONCILE_UNAVAILABLE'] }
    const unresolved = []
    let cleaned = 0
    for (const entry of this.entries()) {
      if (!entry || !['PENDING', 'CREATED'].includes(entry.state)) continue
      let providerObjectId = entry.providerObjectId || ''
      try {
        if (!providerObjectId) {
          if (typeof reconcile !== 'function') { unresolved.push(entry.operationId); continue }
          const result = await reconcile({ ...entry.reconcile })
          providerObjectId = String(result && (result.providerObjectId || result.id) || '').trim()
        }
        if (!providerObjectId) { unresolved.push(entry.operationId); continue }
        await cleanup(providerObjectId, {
          operationId: entry.operationId,
          candidateId: entry.candidateId,
          fixtureRef: entry.fixtureRef,
          localHandle: entry.localHandle,
        })
        this.remove(entry.operationId)
        cleaned += 1
      } catch {
        unresolved.push(entry.operationId)
      }
    }
    return { ok: unresolved.length === 0, cleaned, unresolved }
  }

  clear() { try { this.fs.unlinkSync(this.filePath) } catch (error) { if (error.code !== 'ENOENT') throw error } }
}

function buildAuthFromEnv(fetchImpl) {
  const store = new MemoryTokenStore()
  const auth = new AuthManager(store, { fetch: fetchImpl })
  auth.setDeviceId(process.env.PIKPAK_DEVICE_ID || generateDeviceId())
  return { auth, store }
}

async function loginFromEnv(auth, store, fetchImpl) {
  const user = process.env.PIKPAK_USERNAME || process.env.PIKPAK_USER || ''
  const pass = process.env.PIKPAK_PASSWORD || process.env.PIKPAK_PASS || ''
  if (!user || !pass) throw endpointError('PIKPAK_USERNAME/PIKPAK_PASSWORD are required', 'MISSING_ENV')
  const client = new PikPakClient(auth, store, { fetch: fetchImpl })
  await client.login(user, pass)
}

function usage() {
  console.log('PHASE00:usage --dry-run | --read-only [--candidate T1-C1]')
  console.log('PHASE00:side-effects require --allow-side-effects and a proved reconcileContract')
}

async function runMain(argv = process.argv.slice(2), { fetchImpl = globalThis.fetch, stdout = console, ledgerPath, reconcile, cleanup } = {}) {
  const manifestCheck = validateManifest()
  if (!manifestCheck.ok) throw endpointError(`manifest invalid: ${manifestCheck.errors.join(', ')}`, 'MANIFEST_INVALID')
  if (argv.includes('--help')) { usage(); return 0 }
  const candidates = argv.includes('--candidate') ? [MANIFEST.find((item) => item.candidateId === argv[argv.indexOf('--candidate') + 1])].filter(Boolean) : MANIFEST
  const ledger = new CleanupLedger(ledgerPath || path.join(os.tmpdir(), 'mypikpak-phase00', 'cleanup.json'))
  if (ledger.exists()) {
    const recovery = await ledger.recover({ reconcile, cleanup })
    if (!recovery.ok) {
      stdout.log('PHASE00:cleanup=blocked reason=RECONCILE_UNAVAILABLE')
      return 2
    }
  }
  if (argv.includes('--dry-run') || !argv.includes('--read-only')) {
    stdout.log(`PHASE00:dry-run candidates=${candidates.length} sideEffects=${candidates.filter((item) => item.effect === 'SIDE_EFFECT').length}`)
    return 0
  }
  const allowSideEffects = argv.includes('--allow-side-effects')
  if (candidates.length > 0 && candidates.every((item) => item.effect === 'SIDE_EFFECT')) {
    stdout.log(`PHASE00:side-effect=blocked reason=${allowSideEffects ? 'UNVERIFIED_BLOCK' : 'ALLOW_SIDE_EFFECTS_REQUIRED'}`)
    return 2
  }
  const needsPikPak = candidates.some((item) => item.targetId !== 'T8')
  let pikpak = null
  const targetTrackers = new Map()
  const candidateTrackers = new Map()
  for (const candidate of candidates) {
    if (!targetTrackers.has(candidate.targetId)) targetTrackers.set(candidate.targetId, new TargetBudgetTracker(candidate.targetId))
    candidateTrackers.set(candidate.candidateId, new CombinedBudgetTracker([
      new BudgetTracker(candidate.budget, { targetId: candidate.targetId }), targetTrackers.get(candidate.targetId),
    ]))
  }
  if (needsPikPak) {
    const { auth, store } = buildAuthFromEnv(fetchImpl)
    await loginFromEnv(auth, store, fetchImpl)
    pikpak = new PikPakRequestAdapter({ auth, fetch: fetchImpl })
  }
  const github = candidates.some((item) => item.targetId === 'T8')
    ? new GithubRequestAdapter({ fetch: fetchImpl })
    : null
  const outcomes = []
  for (const candidate of candidates) {
    if (candidate.effect === 'SIDE_EFFECT') {
      outcomes.push({
        candidateId: candidate.candidateId,
        targetId: candidate.targetId,
        outcome: 'BLOCKED_RETRY',
        availability: 'UNKNOWN',
        reason: allowSideEffects ? 'UNVERIFIED_BLOCK' : 'ALLOW_SIDE_EFFECTS_REQUIRED',
      })
      continue
    }
    try {
      const response = candidate.targetId === 'T8'
        ? await github.request(candidate, { budgetTracker: candidateTrackers.get(candidate.candidateId) })
        : await pikpak.request(candidate, { query: {}, budgetTracker: candidateTrackers.get(candidate.candidateId) })
      outcomes.push(normalizeResult(candidate, response, null))
    } catch (error) {
      outcomes.push(normalizeResult(candidate, null, error))
    }
  }
  const grouped = new Map()
  for (const outcome of outcomes) {
    if (!grouped.has(outcome.targetId)) grouped.set(outcome.targetId, [])
    grouped.get(outcome.targetId).push(outcome)
  }
  for (const [targetId, values] of grouped) {
    stdout.log(`PHASE00:target=${targetId} outcome=${aggregateTarget(values).outcome}`)
  }
  const outputIndex = argv.indexOf('--output')
  if (outputIndex >= 0 && argv[outputIndex + 1]) {
    writeMatrix(argv[outputIndex + 1], renderMatrix(outcomes, new Map([...grouped].map(([targetId, values]) => [targetId, aggregateTarget(values)]))))
  }
  return outcomes.some((item) => item.outcome === 'BLOCKED_RETRY') ? 2 : 0
}

async function main(argv = process.argv.slice(2), options = {}) {
  const { stdout = console } = options
  const protectedRoot = path.resolve(options.protectedRoot || path.resolve(__dirname, '..'))
  const before = protectedManifest(protectedRoot)
  let code = 1
  let failure = null
  try {
    code = await runMain(argv, options)
  } catch (error) {
    failure = error
  } finally {
    const diff = compareManifests(before, protectedManifest(protectedRoot))
    if (!diff.ok) {
      stdout.log(`PHASE00:protected-manifest=FAIL changed=${diff.changed.length}`)
      code = 3
      failure = endpointError('protected manifest changed during verification', 'PROTECTED_MANIFEST_DRIFT')
    }
  }
  if (failure) throw failure
  return code
}

if (require.main === module) {
  main().then((code) => { if (code) process.exitCode = code }).catch((error) => {
    console.log(`PHASE00:fail code=${sanitizePublicError(error).code}`)
    process.exitCode = 1
  })
}

module.exports = {
  ACCOUNT_CONTEXTS,
  OUTCOMES,
  MANIFEST,
  FIXTURES,
  FIELD_REGISTRY,
  EXPECTED_FIELDS,
  FROZEN_CANDIDATE_IDS,
  ERROR_KINDS,
  AVAILABILITIES,
  MATRIX_OUTCOMES,
  ALLOWED_TOKENS,
  FROZEN_FIXTURES,
  TARGET_BUDGETS,
  BudgetTracker,
  TargetBudgetTracker,
  CombinedBudgetTracker,
  PikPakRequestAdapter,
  GithubRequestAdapter,
  CleanupLedger,
  aggregateTarget,
  bodyCategory,
  classifyCandidate,
  classifyError,
  normalizeResult,
  renderMatrix,
  sanitizeObservation,
  sanitizePublicError,
  validateManifest,
  validateTargetUrl,
  parseBudget,
  protectedManifest,
  compareManifests,
  verifyFixtureMetadata,
  writeMatrix,
  main,
}
