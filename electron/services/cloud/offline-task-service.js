'use strict'

const { sanitizeErrorReason } = require('../api/pikpak-api-transport')

const MAX_LINKS = 100
const MAX_LINK_LENGTH = 8192
const MAX_BATCH_TEXT_LENGTH = (MAX_LINKS * MAX_LINK_LENGTH) + ((MAX_LINKS - 1) * 2)
const CONTINUE_STATUSES = new Set([400, 409, 422])

function cloudError(message, code) {
  const error = new Error(message)
  error.code = code
  return error
}

function normalizeLink(value) {
  const link = String(value || '').trim()
  if (!link) throw cloudError('link is empty', 'offline_link_empty')
  if (link.length > MAX_LINK_LENGTH) {
    throw cloudError('link exceeds 8192 characters', 'offline_link_too_long')
  }
  let parsed
  try {
    parsed = new URL(link)
  } catch {
    throw cloudError('link is malformed', 'offline_link_invalid')
  }
  const protocol = parsed.protocol.toLowerCase()
  if (protocol === 'magnet:') {
    if (!parsed.searchParams.getAll('xt').some((value) => /^urn:(?:btih|btmh):/i.test(value))) {
      throw cloudError('magnet link has no supported info hash', 'offline_link_invalid')
    }
    return link
  }
  if ((protocol === 'http:' || protocol === 'https:') && parsed.host) return link
  throw cloudError('link protocol is unsupported', 'offline_link_invalid')
}

function batchEntries(text) {
  const input = String(text || '')
  if (input.length > MAX_BATCH_TEXT_LENGTH) {
    throw cloudError('cloud-download input is too large', 'offline_batch_too_large')
  }
  const seen = new Set()
  const entries = []
  input.split(/\r?\n/).forEach((raw, index) => {
    const value = raw.trim()
    if (!value || seen.has(value)) return
    seen.add(value)
    entries.push({ line: index + 1, value })
  })
  if (!entries.length) throw cloudError('no cloud-download links were provided', 'offline_batch_empty')
  if (entries.length > MAX_LINKS) {
    throw cloudError('cloud-download batch exceeds 100 links', 'offline_batch_too_many')
  }
  return entries
}

function failureFor(error, line) {
  const status = Number(error && error.status) || 0
  const code = String(error && error.code || (status ? `api_http_${status}` : 'offline_create_failed'))
    .replace(/[^a-zA-Z0-9_-]/g, '')
    .slice(0, 80) || 'offline_create_failed'
  return {
    line,
    code,
    reason: sanitizeErrorReason(error && error.message, 'cloud-download creation failed'),
  }
}

function canContinue(error) {
  const code = String(error && error.code || '')
  if (code === 'offline_link_invalid' || code === 'offline_link_too_long') return true
  return CONTINUE_STATUSES.has(Number(error && error.status) || 0)
}

class OfflineTaskService {
  constructor(options = {}) {
    if (!options.client) throw new TypeError('client is required')
    if (!options.auth) throw new TypeError('auth is required')
    this._client = options.client
    this._auth = options.auth
    this._markStale = typeof options.markStale === 'function' ? options.markStale : () => {}
    this._readPreferences = typeof options.readPreferences === 'function' ? options.readPreferences : () => ({ btSubfolderFilter: 'off' })
  }

  async createLinks(text, parentId = '') {
    const entries = batchEntries(text)
    const expectedAuthEpoch = this._auth.authEpoch
    const result = {
      total: entries.length,
      attempted: 0,
      succeeded: 0,
      failed: 0,
      failedLines: [],
      unattemptedLines: [],
    }

    for (let index = 0; index < entries.length; index++) {
      const entry = entries[index]
      result.attempted += 1
      try {
        const link = normalizeLink(entry.value)
        const filter = this._readPreferences ? this._readPreferences().btSubfolderFilter : 'off'
        await this._client.offlineAdd(link, parentId, { expectedAuthEpoch, btSubfolderFilter: filter })
        result.succeeded += 1
      } catch (error) {
        result.failed += 1
        result.failedLines.push(failureFor(error, entry.line))
        if (!canContinue(error)) {
          result.unattemptedLines = entries.slice(index + 1).map((item) => item.line)
          break
        }
      }
    }

    if (result.succeeded > 0) this._markStale()
    return result
  }

  createTorrentMagnet(magnet, parentId = '') {
    return this.createLinks(magnet, parentId)
  }

  listTasks() {
    return this._client.listTasks()
  }

  listActiveTasks() {
    return this._client.listActiveTasks()
  }

  async deleteTask(taskId, options = {}) {
    const result = await this._client.deleteTask(taskId, options)
    // Removing only a task record leaves the drive index intact. An explicit
    // linked-file delete changes drive contents, so make the index owner
    // refresh rather than letting Recent/Starred continue to show it.
    if (options && options.deleteFiles === true) this._markStale()
    return result
  }

  clearTasks() {
    return this._client.clearTasks()
  }
}

module.exports = {
  OfflineTaskService,
  MAX_LINKS,
  MAX_LINK_LENGTH,
  MAX_BATCH_TEXT_LENGTH,
  normalizeLink,
  batchEntries,
  canContinue,
}
