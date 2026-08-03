'use strict'

// Port of the static build*/parse* helpers and JSON value extractors in
// src/api/PikPakClient.cpp. Pure functions (no network), so the golden-vector
// tests can lock the request shapes and response parsing without hitting the
// live API. The orchestration (fetch + captcha retry) lives in pikpak-client.js.

const ec = require('./endpoint-config')

function eqFilter(value) {
  return { eq: value }
}

// First string-valued key present in `obj`, scanning `keys` in order.
function firstString(obj, keys) {
  for (const k of keys) {
    const v = obj[k]
    if (typeof v === 'string') return v
  }
  return ''
}

function valueToInt64(value) {
  if (typeof value === 'number') return Math.trunc(value)
  if (typeof value !== 'string') return 0
  const numeric = Number(value)
  if (Number.isFinite(numeric) && /^\s*-?\d/.test(value)) return Math.trunc(numeric)
  const ms = Date.parse(value)
  if (Number.isFinite(ms)) return Math.trunc(ms / 1000)
  return 0
}

function firstInt64(obj, keys) {
  for (const k of keys) {
    const v = valueToInt64(obj[k])
    if (v > 0) return v
  }
  return 0
}

function valueToDouble(value) {
  if (typeof value === 'number') return value
  if (typeof value === 'string') {
    const n = Number(value)
    if (Number.isFinite(n)) return n
  }
  return 0.0
}

function firstDouble(obj, keys) {
  for (const k of keys) {
    const v = valueToDouble(obj[k])
    if (v > 0.0) return v
  }
  return 0.0
}

// Numeric (int) extractor over string-or-number values; matches C++ firstInt.
function firstInt(obj, keys) {
  for (const k of keys) {
    const value = obj[k]
    if (typeof value === 'number') return value
    if (typeof value === 'string') {
      const n = parseInt(value, 10)
      if (Number.isFinite(n)) return n
    }
  }
  return 0
}

function normalizedHttpUrl(value) {
  if (typeof value !== 'string') return ''
  const trimmed = value.trim()
  if (!trimmed) return ''
  let u
  try {
    u = new URL(trimmed)
  } catch {
    return ''
  }
  if (!u.host) return ''
  const scheme = u.protocol.replace(':', '').toLowerCase()
  if (scheme !== 'http' && scheme !== 'https') return ''
  return trimmed
}

function firstHttpString(obj, keys) {
  for (const k of keys) {
    const url = normalizedHttpUrl(obj[k])
    if (url) return url
  }
  return ''
}

// Recursively walks a JSON value (string/array/object) to find the first http URL.
function httpUrlFromJson(value, depth = 0) {
  if (depth > 6) return ''
  if (typeof value === 'string') return normalizedHttpUrl(value)
  if (Array.isArray(value)) {
    for (const item of value) {
      const url = httpUrlFromJson(item, depth + 1)
      if (url) return url
    }
    return ''
  }
  if (!value || typeof value !== 'object') return ''
  const obj = value
  let url = firstHttpString(obj, [
    'web_content_link', 'download_url', 'downloadUrl', 'download_link',
    'downloadLink', 'file_url', 'fileUrl', 'url',
  ])
  if (url) return url
  for (const k of ['data', 'file', 'resource', 'download', 'link', 'medias', 'media', 'original']) {
    url = httpUrlFromJson(obj[k], depth + 1)
    if (url) return url
  }
  return ''
}

function pathSegment(value) {
  return encodeURIComponent(value)
}

function jsonErrorReason(doc) {
  if (!doc || typeof doc !== 'object') return ''
  let reason = firstString(doc, ['error_description', 'error', 'error_code', 'message'])
  if (!reason && doc.data && typeof doc.data === 'object') reason = jsonErrorReason(doc.data)
  return reason
}

function looksLikeCaptchaError(doc, raw) {
  if (jsonErrorReason(doc).toLowerCase().includes('captcha')) return true
  return typeof raw === 'string' && raw.includes('captcha')
}

function buildJsonMutation(path, body, method = 'POST') {
  return {
    url: `https://${ec.driveHost()}${path}`,
    headers: { 'Content-Type': 'application/json', Accept: 'application/json' },
    method,
    body: JSON.stringify(body),
  }
}

function normalizeFileSortOptions(options = {}) {
  if (!options || typeof options !== 'object') return {}
  const sort = String(options.sort || '').trim()
  const direction = String(options.sort_direction || options.sortDirection || '').trim().toLowerCase()
  const allowedSorts = new Set(['name', 'modifiedTime', 'size'])
  if (!allowedSorts.has(sort)) return {}
  if (direction !== 'asc' && direction !== 'desc') return {}
  return { sort, sort_direction: direction }
}

function buildFilesRequest(filters, pageToken, parentId = '', options = {}) {
  const url = new URL(`https://${ec.driveHost()}/drive/v1/files`)
  url.searchParams.set('limit', '100')
  url.searchParams.set('thumbnail_size', 'SIZE_LARGE')
  url.searchParams.set('with_audit', 'true')
  url.searchParams.set('filters', JSON.stringify(filters))
  if (parentId) url.searchParams.set('parent_id', parentId)
  if (pageToken) url.searchParams.set('page_token', pageToken)
  const sort = normalizeFileSortOptions(options)
  if (sort.sort) url.searchParams.set('sort', sort.sort)
  if (sort.sort_direction) url.searchParams.set('sort_direction', sort.sort_direction)
  return { url: url.toString(), headers: { Accept: 'application/json' }, method: 'GET' }
}

function buildListFilesRequest(parentId, pageToken, options = {}) {
  const filters = {
    phase: eqFilter('PHASE_TYPE_COMPLETE'),
    trashed: eqFilter(false),
  }
  return buildFilesRequest(filters, pageToken, parentId, options)
}

function buildListTrashRequest(pageToken) {
  const filters = {
    phase: eqFilter('PHASE_TYPE_COMPLETE'),
    trashed: eqFilter(true),
  }
  return buildFilesRequest(filters, pageToken)
}

function parseFileListResponse(raw) {
  let doc
  try {
    doc = JSON.parse(raw)
  } catch (e) {
    return { ok: false, error: e.message, files: [], nextPageToken: '' }
  }
  if (!doc || typeof doc !== 'object') return { ok: false, error: 'response is not an object', files: [], nextPageToken: '' }
  let root = doc
  if (root.data && typeof root.data === 'object') root = root.data
  const filesValue = root.files
  if (!Array.isArray(filesValue)) return { ok: false, error: 'response missing files array', files: [], nextPageToken: '' }
  const files = filesValue.map((obj) => {
    if (!obj || typeof obj !== 'object') return null
    const entry = {
      id: obj.id || '',
      parentId: obj.parent_id || '',
      name: obj.name || '',
      kind: obj.kind || '',
      mimeType: obj.mime_type || '',
      size: valueToInt64(obj.size),
      created: 0,
      modified: 0,
      starred: !!obj.starred,
      thumbnailUrl: firstString(obj, ['thumbnail_link', 'thumbnail_url', 'web_content_link']),
    }
    entry.created = valueToInt64(obj.created_time) || valueToInt64(obj.user_created_time)
    entry.modified = valueToInt64(obj.modified_time) || valueToInt64(obj.user_modified_time) || valueToInt64(obj.updated_time)
    return entry
  }).filter(Boolean)
  return { ok: true, error: '', files, nextPageToken: firstString(root, ['next_page_token', 'nextPageToken']) }
}

function buildDownloadUrlRequest(fileId) {
  const url = new URL(`https://${ec.driveHost()}/drive/v1/files/${pathSegment(fileId.trim())}`)
  url.searchParams.set('_download', '')
  return { url: url.toString().replace(/=$/, ''), headers: { Accept: 'application/json' }, method: 'GET' }
}

function parseFileUrlResponse(raw) {
  const plain = normalizedHttpUrl(typeof raw === 'string' ? raw : String(raw))
  if (plain) return { ok: true, error: '', url: plain }
  let doc
  try {
    doc = JSON.parse(raw)
  } catch (e) {
    return { ok: false, error: e.message, url: '' }
  }
  let url = ''
  if (doc && typeof doc === 'object') url = httpUrlFromJson(doc)
  if (!url) return { ok: false, error: 'response missing direct file URL', url: '' }
  return { ok: true, error: '', url }
}

function buildMediasRequest(fileId) {
  return {
    url: `https://${ec.driveHost()}/drive/v1/files/${pathSegment(fileId.trim())}/medias`,
    headers: { Accept: 'application/json' },
    method: 'GET',
  }
}

function isOriginalMedia(rendition) {
  const category = (rendition.category || '').toLowerCase()
  const quality = (rendition.quality || '').toLowerCase()
  const transcode = (rendition.transcode || '').toLowerCase()
  if (category.includes('original') || quality.includes('original')) return true
  if (category.includes('transcoding') || category.includes('hls')) return false
  return transcode === '' || transcode === 'none' || transcode === 'original' || transcode === 'false'
}

function qualityRank(rendition) {
  const quality = (rendition.quality || '').toLowerCase()
  const category = (rendition.category || '').toLowerCase()
  const transcode = (rendition.transcode || '').toLowerCase()
  if (quality.includes('original') || category.includes('original') || transcode === 'none') return 100000
  const m = quality.match(/(\d{3,4})/)
  if (m) return parseInt(m[1], 10)
  if (quality.includes('4k')) return 4000
  if (quality.includes('2k')) return 2000
  if (quality.includes('hd')) return 720
  return 0
}

function parseMediasResponse(raw) {
  let doc
  try {
    doc = JSON.parse(raw)
  } catch (e) {
    return { ok: false, error: e.message, renditions: [], originalUrl: '' }
  }
  if (!doc || typeof doc !== 'object') return { ok: false, error: 'response is not an object', renditions: [], originalUrl: '' }
  let root = doc
  if (root.data && typeof root.data === 'object') root = root.data
  let mediasValue = root.medias
  if (!Array.isArray(mediasValue) && root.file && typeof root.file === 'object') mediasValue = root.file.medias
  if (!Array.isArray(mediasValue)) mediasValue = root.list
  const result = { renditions: [], originalUrl: '' }
  if (Array.isArray(mediasValue)) {
    for (const item of mediasValue) {
      if (!item || typeof item !== 'object') continue
      const rendition = {
        category: firstString(item, ['category', 'type']),
        transcode: firstString(item, ['transcode', 'transcode_type', 'transcodeType']),
        quality: firstString(item, ['quality', 'name', 'display_name', 'resolution']),
        url: httpUrlFromJson(item.link),
      }
      if (!rendition.url) rendition.url = firstHttpString(item, ['url', 'download_url', 'downloadUrl', 'web_content_link'])
      if (!rendition.url) rendition.url = httpUrlFromJson(item)
      if (!rendition.url) continue
      if (!rendition.quality) rendition.quality = isOriginalMedia(rendition) ? 'Original' : firstString(item, ['label', 'title'])
      if (!rendition.quality) rendition.quality = 'Auto'
      if (!result.originalUrl && isOriginalMedia(rendition)) result.originalUrl = rendition.url
      result.renditions.push(rendition)
    }
  }
  if (!result.originalUrl) {
    result.originalUrl = firstHttpString(root, ['original_url', 'originalUrl', 'web_content_link', 'download_url', 'downloadUrl'])
    if (!result.originalUrl) result.originalUrl = httpUrlFromJson(root.original)
  }
  if (result.renditions.length === 0 && result.originalUrl) {
    result.renditions.push({ quality: 'Original', url: result.originalUrl, category: 'original', transcode: '' })
  }
  if (result.renditions.length === 0) return { ok: false, error: 'response missing media URLs', renditions: [], originalUrl: '' }
  // stable sort by descending quality rank
  const indexed = result.renditions.map((r, i) => ({ r, i }))
  indexed.sort((a, b) => qualityRank(b.r) - qualityRank(a.r) || a.i - b.i)
  result.renditions = indexed.map((x) => x.r)
  return { ok: true, error: '', renditions: result.renditions, originalUrl: result.originalUrl }
}

function mediasResultToVariantMap(result) {
  const renditions = result.renditions.map((r) => ({
    quality: r.quality, transcode: r.transcode, url: r.url, category: r.category,
  }))
  const preferred = result.originalUrl || (renditions.length ? renditions[0].url : '')
  return { renditions, originalUrl: result.originalUrl, preferredUrl: preferred }
}

function buildAboutRequest() {
  return { url: `https://${ec.driveHost()}/drive/v1/about`, headers: { Accept: 'application/json' }, method: 'GET' }
}

function buildVipRequest() {
  return { url: `https://${ec.driveHost()}/drive/v1/privilege/vip`, headers: { Accept: 'application/json' }, method: 'GET' }
}

function buildUserMeRequest() {
  return { url: `https://${ec.userHost()}/v1/user/me`, headers: { Accept: 'application/json' }, method: 'GET' }
}

function parseAboutResponse(raw) {
  let doc
  try {
    doc = JSON.parse(raw)
  } catch (e) {
    return { ok: false, error: e.message, used: 0, total: 0 }
  }
  if (!doc || typeof doc !== 'object') return { ok: false, error: 'response is not an object', used: 0, total: 0 }
  let root = doc
  if (root.data && typeof root.data === 'object') root = root.data
  const quota = root.quota && typeof root.quota === 'object' ? root.quota
    : root.quota_info && typeof root.quota_info === 'object' ? root.quota_info
      : root.quotaInfo && typeof root.quotaInfo === 'object' ? root.quotaInfo
        : root.storage && typeof root.storage === 'object' ? root.storage
          : root.space && typeof root.space === 'object' ? root.space
            : root
  return {
    ok: true, error: '',
    used: firstInt64(quota, ['used', 'usage', 'space_used', 'quota_used', 'used_size', 'usage_size', 'usage_in_bytes', 'drive_used']),
    total: firstInt64(quota, ['total', 'limit', 'space_total', 'quota_total', 'total_size', 'quota', 'capacity']),
  }
}

function parseVipResponse(raw) {
  let doc
  try {
    doc = JSON.parse(raw)
  } catch (e) {
    return { ok: false, error: e.message, active: false, expiresAt: '' }
  }
  if (!doc || typeof doc !== 'object') return { ok: false, error: 'response is not an object', active: false, expiresAt: '' }
  let root = doc
  if (root.data && typeof root.data === 'object') root = root.data
  const status = firstString(root, ['status', 'vip_status', 'privilege_status'])
  const type = firstString(root, ['type', 'vip_type', 'privilege_type', 'membership_type']).toLowerCase()
  const statusLower = status.toLowerCase()
  const inactiveTypes = new Set(['novip', 'no_vip', 'none', 'free', 'invalid', 'expired'])
  const activeTypes = new Set(['vip', 'platinum', 'premium', 'standard', 'supervip'])
  let active = !!root.vip || !!root.is_vip ||
    statusLower === 'active' || statusLower === 'valid' || status === '1' ||
    activeTypes.has(type) || (!!type && !inactiveTypes.has(type) && statusLower !== 'invalid')
  if (root.expired === true || root.is_expired === true) active = false
  return {
    ok: true,
    error: '',
    active,
    expiresAt: firstString(root, ['expires_at', 'expire_time', 'vip_expire', 'end_time', 'expire', 'expires', 'expired_at', 'valid_until']),
    type,
    status,
  }
}

function parseUserMeResponse(raw) {
  let doc
  try {
    doc = JSON.parse(raw)
  } catch (e) {
    return { ok: false, error: e.message }
  }
  if (!doc || typeof doc !== 'object') return { ok: false, error: 'response is not an object' }
  let root = doc
  if (root.data && typeof root.data === 'object') root = root.data
  if (root.user && typeof root.user === 'object') root = root.user
  if (root.account && typeof root.account === 'object') root = root.account
  const emailObj = root.email && typeof root.email === 'object' ? root.email : {}
  const phoneObj = root.phone && typeof root.phone === 'object' ? root.phone : {}
  const email = firstString(root, ['email', 'mail', 'email_address']) || firstString(emailObj, ['value', 'address'])
  const phoneNumber = firstString(root, ['phone_number', 'phoneNumber', 'phone']) || firstString(phoneObj, ['value', 'number'])
  const name = firstString(root, [
    'name', 'username', 'user_name', 'nickname', 'display_name', 'displayName',
    'given_name', 'family_name',
  ]) || email || phoneNumber
  return {
    ok: true,
    error: '',
    id: firstString(root, ['sub', 'id', 'user_id', 'uid']),
    name,
    email,
    phoneNumber,
    avatarUrl: firstHttpString(root, ['picture', 'avatar', 'avatar_url', 'avatarUrl']),
    locale: firstString(root, ['locale', 'language']),
    createdAt: firstString(root, ['created_at', 'create_time', 'createdAt']) || firstInt64(root, ['created_at', 'create_time', 'createdAt']),
    passwordUpdatedAt: firstString(root, ['password_updated_at', 'password_update_time', 'passwordUpdatedAt']) ||
      firstInt64(root, ['password_updated_at', 'password_update_time', 'passwordUpdatedAt']),
  }
}

// --- drive mutations ---
function buildMkdirRequest(name, parentId) {
  return buildJsonMutation('/drive/v1/files', {
    kind: 'drive#folder', name, parent_id: parentId,
  })
}
function parseCreateFolderResponse(raw) {
  let doc
  try {
    doc = JSON.parse(raw)
  } catch {
    return { ok: false, error: 'mkdir_response_malformed', id: '' }
  }
  const file = doc && typeof doc === 'object' && doc.file && typeof doc.file === 'object'
    ? doc.file
    : null
  const id = file && typeof file.id === 'string' ? file.id.trim() : ''
  if (!id || id.length > 1024 || /[\x00-\x1f\x7f]/.test(id)) {
    return { ok: false, error: 'mkdir_response_malformed', id: '' }
  }
  return { ok: true, error: '', id }
}
function buildRenameRequest(fileId, name) {
  return buildJsonMutation(`/drive/v1/files/${pathSegment(fileId)}`, { name }, 'PATCH')
}
function buildBatchMoveRequest(ids, toParentId) {
  return buildJsonMutation('/drive/v1/files:batchMove', { ids, to: { parent_id: toParentId } })
}
function buildBatchCopyRequest(ids, toParentId) {
  return buildJsonMutation('/drive/v1/files:batchCopy', { ids, to: { parent_id: toParentId } })
}
function buildStarRequest(fileId, starred) {
  return buildJsonMutation(`/drive/v1/files:${starred ? 'star' : 'unstar'}`, { ids: [fileId] })
}

function buildSearchFilesRequest(keyword, filters = {}, pageToken = '', parentId = '') {
  const normalized = String(keyword || '').trim()
  if (!normalized) throw new Error('search keyword is empty')
  const queryFilters = { phase: eqFilter('PHASE_TYPE_COMPLETE'), trashed: eqFilter(false), name: { contains: normalized } }
  if (filters && filters.parentId) queryFilters.parent_id = eqFilter(String(filters.parentId))
  if (filters && filters.kind) queryFilters.kind = eqFilter(String(filters.kind))
  if (filters && Array.isArray(filters.types) && filters.types.length) {
    const types = filters.types.map(value => String(value)).filter(Boolean)
    if (types.includes('starred')) queryFilters.starred = eqFilter(true)
    const kinds = types.filter(value => value !== 'starred').map(value => value === 'folder' ? 'drive#folder' : value === 'file' ? 'drive#file' : value)
    if (kinds.length) queryFilters.kind = { in: kinds }
  }
  if (filters && Array.isArray(filters.sources) && filters.sources.length) queryFilters.source = { in: filters.sources.map(value => String(value)).filter(Boolean) }
  return buildFilesRequest(queryFilters, pageToken, parentId || filters.parentId || '')
}

function buildFileDetailRequest(fileId) {
  const id = String(fileId || '').trim()
  if (!id || /[\x00-\x1f\x7f]/.test(id)) throw new Error('file id is invalid')
  const url = new URL(`https://${ec.driveHost()}/drive/v1/files/${pathSegment(id)}`)
  return { url: url.toString(), headers: { Accept: 'application/json' }, method: 'GET' }
}

function parseFileDetailResponse(raw) {
  let doc
  try { doc = JSON.parse(raw) } catch { return { ok: false, error: 'response is not an object' } }
  const obj = doc && doc.data && typeof doc.data === 'object' ? doc.data : doc
  if (!obj || typeof obj !== 'object') return { ok: false, error: 'response is not an object' }
  return { ok: true, value: {
    id: String(obj.id || ''), name: String(obj.name || ''), kind: String(obj.kind || ''),
    parentId: String(obj.parent_id || obj.parentId || ''), parentName: String(obj.parent_name || ''),
    source: String(obj.source || obj.origin || ''),
    mimeType: String(obj.mime_type || obj.mimeType || ''), size: valueToInt64(obj.size),
    createdTime: valueToInt64(obj.created_time || obj.user_created_time),
    modifiedTime: valueToInt64(obj.modified_time || obj.user_modified_time || obj.updated_time),
  } }
}
function buildBatchStarRequest(ids, starred) {
  return buildJsonMutation(`/drive/v1/files:${starred ? 'star' : 'unstar'}`, { ids })
}
function buildBatchTrashRequest(ids) {
  return buildJsonMutation('/drive/v1/files:batchTrash', { ids })
}
function buildBatchUntrashRequest(ids) {
  return buildJsonMutation('/drive/v1/files:batchUntrash', { ids })
}
function buildBatchDeleteRequest(ids) {
  return buildJsonMutation('/drive/v1/files:batchDelete', { ids })
}
function buildOfflineAddRequest(sourceUrl, parentId = '', options = {}) {
  const body = {
    kind: 'drive#file',
    upload_type: 'UPLOAD_TYPE_URL',
    url: { url: sourceUrl },
    params: { from: 'manual', with_thumbnail: 'true' },
  }
  if (options && (options.btSubfolderFilter === 'off' || options.btSubfolderFilter === 'smart')) {
    body.params.bt_subfolder_filter = options.btSubfolderFilter
  }
  const destination = String(parentId || '').trim()
  if (destination) body.parent_id = destination
  else body.folder_type = 'DOWNLOAD'
  return buildJsonMutation('/drive/v1/files', body)
}

// --- tasks ---
function buildListTasksRequest(phases, pageToken = '') {
  const u = new URL(`https://${ec.driveHost()}/drive/v1/tasks`)
  u.searchParams.set('type', 'offline')
  u.searchParams.set('limit', '100')
  const phaseFilter = (Array.isArray(phases) ? phases : [phases])
    .map((value) => String(value || '').trim())
    .filter(Boolean)
    .join(',')
  u.searchParams.set('filters', JSON.stringify({ phase: { in: phaseFilter } }))
  if (String(pageToken || '').trim()) u.searchParams.set('page_token', String(pageToken).trim())
  u.searchParams.set('thumbnail_size', 'SIZE_SMALL')
  u.searchParams.set('with', 'reference_resource')
  return { url: u.toString(), headers: { Accept: 'application/json' }, method: 'GET' }
}
// `delete_files` is a URL query, not a body field. It stays 'false' unless the
// caller explicitly opts in, so an omitted option can never widen a delete.
function buildDeleteTaskRequest(taskIds, options = {}) {
  const ids = (Array.isArray(taskIds) ? taskIds : [taskIds])
    .map((value) => String(value || '').trim())
    .filter(Boolean)
  const u = new URL(`https://${ec.driveHost()}/drive/v1/tasks`)
  u.searchParams.set('delete_files', options.deleteFiles === true ? 'true' : 'false')
  for (const id of ids) u.searchParams.append('task_ids', id)
  return { url: u.toString(), headers: { Accept: 'application/json' }, method: 'DELETE', body: '' }
}

function taskText(value, fallback = '') {
  const text = String(value || '').replace(/[\r\n\t]+/g, ' ').trim().slice(0, 240)
  if (!text) return fallback
  if (/\b(?:magnet|https?):/i.test(text)) return fallback
  if (/\b(?:access_token|refresh_token|captcha_token|provider_token|device_code|client_secret|password)\b\s*[:=]/i.test(text)) {
    return fallback
  }
  return text
}

function taskPhaseText(value) {
  const text = taskText(value)
  return /^[a-zA-Z0-9_:-]{1,80}$/.test(text) ? text : ''
}

function taskMimeType(value) {
  const text = taskText(value)
  return /^[a-zA-Z0-9!#$&^_.+-]+\/[a-zA-Z0-9!#$&^_.+-]+$/.test(text) ? text : ''
}

function parseOfflineAddResponse(raw) {
  let doc
  try {
    doc = JSON.parse(raw)
  } catch (e) {
    return { ok: false, error: e.message, taskId: '', fileId: '' }
  }
  if (!doc || typeof doc !== 'object') {
    return { ok: false, error: 'response is not an object', taskId: '', fileId: '' }
  }
  const root = doc.data && typeof doc.data === 'object' ? doc.data : doc
  const task = root.task && typeof root.task === 'object' ? root.task : root
  const file = root.file && typeof root.file === 'object'
    ? root.file
    : (task.file && typeof task.file === 'object' ? task.file : {})
  const taskId = firstString(task, ['id', 'task_id', 'taskId'])
  const fileId = firstString(file, ['id', 'file_id', 'fileId']) || firstString(task, ['file_id', 'fileId'])
  if (!taskId && !fileId) {
    return { ok: false, error: 'response missing task and file identifiers', taskId: '', fileId: '' }
  }
  return {
    ok: true,
    error: '',
    taskId,
    fileId,
  }
}

function parseTaskListResponse(raw) {
  let doc
  try {
    doc = JSON.parse(raw)
  } catch (e) {
    return { ok: false, error: e.message, tasks: [], nextPageToken: '' }
  }
  if (!doc || typeof doc !== 'object') {
    return { ok: false, error: 'response is not an object', tasks: [], nextPageToken: '' }
  }
  let root = doc
  if (root.data && typeof root.data === 'object') root = root.data
  const tasksValue = root.tasks
  if (!Array.isArray(tasksValue)) {
    return { ok: false, error: 'response missing tasks array', tasks: [], nextPageToken: '' }
  }
  const tasks = tasksValue.map((obj) => {
    if (!obj || typeof obj !== 'object') return null
    const reference = ['reference_resource', 'referenceResource', 'file', 'resource']
      .map((key) => obj[key])
      .find((value) => value && typeof value === 'object' && !Array.isArray(value)) || {}
    let progress = firstDouble(obj, ['progress', 'progress_percent', 'percent'])
    if (progress > 1.0) progress /= 100.0
    return {
      id: firstString(obj, ['id', 'task_id', 'taskId']),
      fileId: firstString(obj, ['file_id', 'fileId']) || firstString(reference, ['id', 'file_id', 'fileId']),
      name: taskText(firstString(obj, ['name', 'file_name', 'title'])) ||
        taskText(firstString(reference, ['name', 'file_name', 'title']), '离线任务'),
      phase: taskPhaseText(firstString(obj, ['phase', 'status'])),
      progress,
      size: firstInt64(obj, ['size', 'file_size', 'total_size']) ||
        firstInt64(reference, ['size', 'file_size', 'total_size']),
      mimeType: taskMimeType(firstString(reference, ['mime_type', 'mimeType'])),
      message: taskText(firstString(obj, ['message', 'error', 'error_message'])),
    }
  }).filter(Boolean)
  return {
    ok: true,
    error: '',
    tasks,
    nextPageToken: firstString(root, ['next_page_token', 'nextPageToken']),
  }
}

// --- shares ---
function buildShareCreateRequest(fileIds, passCode, expireDays) {
  const body = { file_ids: fileIds, share_to: 'publiclink' }
  if (passCode) body.pass_code = passCode
  body.pass_code_option = passCode ? 'REQUIRED' : 'NOT_REQUIRED'
  if (expireDays > 0) body.expiration_days = expireDays
  return buildJsonMutation('/drive/v1/share', body)
}
function buildShareListRequest(pageToken = '', options = {}) {
  const path = options.legacy ? '/drive/v1/share' : '/drive/v1/share/list'
  const u = new URL(`https://${ec.driveHost()}${path}`)
  u.searchParams.set('limit', '100')
  if (!options.legacy) u.searchParams.set('thumbnail_size', 'SIZE_SMALL')
  if (String(pageToken || '').trim()) u.searchParams.set('page_token', String(pageToken).trim())
  return { url: u.toString(), headers: { Accept: 'application/json' }, method: 'GET' }
}
function buildShareBatchDeleteRequest(ids) {
  return buildJsonMutation('/drive/v1/share:batchDelete', { ids })
}
function buildShareUpdateRequest(shareId, passCode) {
  const body = { share_id: String(shareId || '').trim(), pass_code_option: passCode ? 'REQUIRED' : 'NOT_REQUIRED' }
  if (passCode) body.pass_code = String(passCode)
  return buildJsonMutation('/drive/v1/share', body, 'PATCH')
}
function buildDecompressListRequest(fileId, entryPath = '') {
  return buildJsonMutation('/decompress/v1/list', { file_id: String(fileId || '').trim(), path: String(entryPath || '') })
}
function buildDecompressStartRequest(fileId, entryIndexes, destParentId) {
  return buildJsonMutation('/decompress/v1/start', { file_id: String(fileId || '').trim(), entry_indexes: Array.isArray(entryIndexes) ? entryIndexes : [], dest_parent_id: String(destParentId || '').trim() })
}
function buildDecompressProgressRequest(taskId) {
  const url = new URL(`https://${ec.driveHost()}/decompress/v1/progress`)
  url.searchParams.set('task_id', String(taskId || '').trim())
  return { url: url.toString(), method: 'GET', headers: { Accept: 'application/json' } }
}
function parseDecompressListResponse(raw) {
  let doc; try { doc = JSON.parse(raw) } catch { return { ok: false, error: 'response is not an object', entries: [] } }
  const root = doc && doc.data && typeof doc.data === 'object' ? doc.data : doc
  if (!root || !Array.isArray(root.entries)) return { ok: false, error: 'response missing entries', entries: [] }
  const entries = root.entries.map((entry, index) => ({ index, name: String(entry && entry.name || ''), kind: String(entry && entry.kind || 'file'), size: valueToInt64(entry && entry.size) })).filter(entry => entry.name)
  return { ok: true, entries, hasMore: !!(root && (root.has_more || root.hasMore)) }
}
function parseDecompressProgressResponse(raw) {
  let doc; try { doc = JSON.parse(raw) } catch { return { ok: false, error: 'response is not an object' } }
  const root = doc && doc.data && typeof doc.data === 'object' ? doc.data : doc
  const state = String(root && root.state || root && root.phase || 'unknown')
  const rawPercent = Number(root && (root.percent == null ? root.progress : root.percent)) || 0
  const percent = Math.max(0, Math.min(1, rawPercent > 1 ? rawPercent / 100 : rawPercent))
  const allowedErrors = new Set(['unsupported', 'permission_denied', 'not_found', 'cancelled', 'timeout', 'network'])
  const errorValue = String(root && root.error || '').toLowerCase()
  return { ok: true, value: { state, percent, error: allowedErrors.has(errorValue) ? errorValue : '' } }
}
function buildShareGetRequest(shareId, passCode, pageToken = '') {
  const u = new URL(`https://${ec.driveHost()}/drive/v1/share`)
  u.searchParams.set('share_id', shareId.trim())
  if (passCode.trim()) u.searchParams.set('pass_code', passCode.trim())
  u.searchParams.set('limit', '100')
  u.searchParams.set('thumbnail_size', 'SIZE_LARGE')
  if (String(pageToken || '').trim()) u.searchParams.set('page_token', String(pageToken).trim())
  return { url: u.toString(), headers: { Accept: 'application/json' }, method: 'GET' }
}
function buildShareSaveRequest(shareId, passCode, fileIds, destId) {
  const body = { share_id: shareId.trim(), file_ids: fileIds, parent_id: destId.trim() }
  if (passCode.trim()) body.pass_code = passCode.trim()
  return buildJsonMutation('/drive/v1/share/restore', body)
}

function buildPhraseQueryRequest(shareCode) {
  const u = new URL(`https://${ec.driveHost()}/phrase/v1/content/list`)
  u.searchParams.set('type', 'share')
  u.searchParams.set('phrase', String(shareCode || '').trim())
  return { url: u.toString(), headers: { Accept: 'application/json' }, method: 'GET' }
}

function buildPhraseInfoRequest(shareId) {
  const u = new URL(`https://${ec.driveHost()}/phrase/v1/content/info/share`)
  u.searchParams.set('id', String(shareId || '').trim())
  return { url: u.toString(), headers: { Accept: 'application/json' }, method: 'GET' }
}

function buildPhraseCreateRequest(fileIds, expireDays) {
  return buildJsonMutation('/phrase/v1/content/share', {
    type: 'share', file_ids: Array.isArray(fileIds) ? fileIds.map((id) => String(id || '').trim()).filter(Boolean) : [], expiration_days: expireDays,
  })
}

function buildPhraseUpdateRequest(shareId, expireDays, passCode = '') {
  return buildJsonMutation('/phrase/v1/content/share', {
    type: 'share', share_id: String(shareId || '').trim(), expiration_days: expireDays, pass_code: String(passCode || ''),
  }, 'PATCH')
}

function phrasePayload(raw) {
  let doc
  try { doc = JSON.parse(raw) } catch { return null }
  if (!doc || typeof doc !== 'object') return null
  const root = doc.data && typeof doc.data === 'object' && !Array.isArray(doc.data) ? doc.data : doc
  const row = Array.isArray(root.items) ? root.items[0] : (Array.isArray(root.list) ? root.list[0] : root)
  return row && typeof row === 'object' && !Array.isArray(row) ? row : null
}

function parsePhraseShareResponse(raw) {
  const row = phrasePayload(raw)
  if (!row) return { ok: false, error: 'phrase response malformed' }
  const shareId = firstString(row, ['share_id', 'shareId', 'id'])
  const shareCode = firstString(row, ['share_code', 'shareCode', 'phrase', 'code'])
  if (!shareId || !shareCode) return { ok: false, error: 'phrase response missing required fields' }
  return { ok: true, shareId, shareCode }
}

function parsePhraseStatusResponse(raw) {
  const row = phrasePayload(raw)
  if (!row) return { ok: false, error: 'phrase response malformed' }
  const status = firstString(row, ['status', 'state'])
  if (!status) return { ok: false, error: 'phrase response missing status' }
  return { ok: true, status }
}

function extractShareIdFromLink(text) {
  const trimmed = (text || '').trim()
  if (!trimmed) return ''
  let u
  try {
    u = new URL(trimmed)
  } catch {
    u = null
  }
  if (u) {
    let value = (u.searchParams.get('share_id') || '').trim()
    if (!value) value = (u.searchParams.get('id') || '').trim()
    if (value) return value
    const segments = u.pathname.split('/').filter(Boolean)
    for (let i = 0; i + 1 < segments.length; i++) {
      if (segments[i] === 's') return decodeURIComponent(segments[i + 1]).trim()
    }
  }
  let m = trimmed.match(/(?:share_id|id)=([A-Za-z0-9_-]+)/i)
  if (m) return m[1]
  m = trimmed.match(/\/s\/([A-Za-z0-9_-]+)/i)
  if (m) return m[1]
  return ''
}

function extractSharePassCodeFromLink(text) {
  const trimmed = (text || '').trim()
  if (!trimmed) return ''
  let u
  try {
    u = new URL(trimmed)
  } catch {
    u = null
  }
  if (u) {
    for (const k of ['pass_code', 'passcode', 'pwd', 'code']) {
      const value = (u.searchParams.get(k) || '').trim()
      if (value) return value
    }
  }
  const m = trimmed.match(/(?:pass_code|passcode|pwd|code)=([A-Za-z0-9_-]+)/i)
  return m ? m[1] : ''
}

// Normalize a create-response payload: descend into `data`, then the
// `share`/`share_info`/`shareInfo` sub-object if present.
function shareInfoPayloadObject(root) {
  let node = root && root.data && typeof root.data === 'object' ? root.data : root
  for (const key of ['share', 'share_info', 'shareInfo']) {
    if (node && node[key] && typeof node[key] === 'object') return node[key]
  }
  return node
}

// Build a ShareInfo from a single share object (key order matches C++).
function parseShareInfoObject(obj) {
  const expiryRaw = firstString(obj, ['expire_time', 'expireTime', 'expiration', 'expires_at'])
  const expiry = /^\d+$/.test(expiryRaw) ? new Date(Number(expiryRaw) * 1000).toISOString() : expiryRaw
  const share = {
    id: firstString(obj, ['share_id', 'shareId', 'id']),
    title: firstString(obj, ['title', 'name', 'share_text']),
    url: firstString(obj, ['share_url', 'shareUrl', 'url']),
    passCode: firstString(obj, ['pass_code', 'passCode']),
    expireTime: expiry,
    fileCount: firstInt(obj, ['file_count', 'fileCount', 'file_num']),
    viewCount: firstInt(obj, ['view_count', 'viewCount', 'views']),
    createdTime: firstString(obj, ['created_time', 'createdTime', 'created_at']),
  }
  if (Array.isArray(obj.files)) {
    share.fileCount = share.fileCount || obj.files.length
    share.fileIds = obj.files
      .map((f) => (f && typeof f === 'object' ? firstString(f, ['id', 'file_id', 'fid']) : (typeof f === 'string' ? f : '')))
      .filter(Boolean)
  } else {
    share.fileIds = []
  }
  return share
}

function parseShareCreateResponse(raw) {
  let doc
  try {
    doc = JSON.parse(raw)
  } catch (e) {
    return { ok: false, error: e.message }
  }
  if (!doc || typeof doc !== 'object') return { ok: false, error: 'response is not an object' }
  const root = shareInfoPayloadObject(doc)
  const share = parseShareInfoObject(root)
  if (!share.id && !share.url) return { ok: false, error: 'response missing share id/url' }
  return { ok: true, error: '', ...share }
}

function parseShareListResponse(raw) {
  let doc
  try {
    doc = JSON.parse(raw)
  } catch (e) {
    return { ok: false, error: e.message, shares: [], nextPageToken: '' }
  }
  if (!doc || typeof doc !== 'object') return { ok: false, error: 'response is not an object', shares: [], nextPageToken: '' }
  let root = doc
  if (root.data && typeof root.data === 'object' && !Array.isArray(root.data)) root = root.data
  // The shares array hides under several possible keys.
  let sharesValue = Array.isArray(doc.data) ? doc.data : root.shares
  if (!Array.isArray(sharesValue)) sharesValue = root.share_list
  if (!Array.isArray(sharesValue)) sharesValue = root.shareList
  if (!Array.isArray(sharesValue)) sharesValue = root.list
  if (!Array.isArray(sharesValue)) return { ok: false, error: 'response missing shares array', shares: [], nextPageToken: '' }
  if (sharesValue.some((obj) => !obj || typeof obj !== 'object' || Array.isArray(obj))) {
    return { ok: false, error: 'response contains malformed share row', shares: [], nextPageToken: '' }
  }
  const shares = sharesValue.map((obj) => parseShareInfoObject(obj))
  if (shares.some((share) => !share.id)) {
    return { ok: false, error: 'response contains share without id', shares: [], nextPageToken: '' }
  }
  let nextPageToken = ''
  let pageTokenFound = false
  const tokenRoots = root === doc ? [root] : [root, doc]
  for (const tokenRoot of tokenRoots) {
    for (const key of ['next_page_token', 'nextPageToken', 'page_token']) {
      if (!Object.prototype.hasOwnProperty.call(tokenRoot, key)) continue
      if (typeof tokenRoot[key] !== 'string') {
        return { ok: false, error: 'response contains malformed page token', shares: [], nextPageToken: '' }
      }
      nextPageToken = tokenRoot[key]
      pageTokenFound = true
      break
    }
    if (pageTokenFound) break
  }
  return { ok: true, error: '', shares, nextPageToken }
}

module.exports = {
  eqFilter, firstString, valueToInt64, firstInt64, valueToDouble, firstDouble,
  normalizedHttpUrl, firstInt, firstHttpString, httpUrlFromJson, pathSegment, jsonErrorReason,
  looksLikeCaptchaError, buildJsonMutation, buildFilesRequest,
  normalizeFileSortOptions, buildListFilesRequest, buildSearchFilesRequest, buildListTrashRequest, parseFileListResponse,
  buildDownloadUrlRequest, parseFileUrlResponse, buildFileDetailRequest, parseFileDetailResponse, buildMediasRequest,
  parseMediasResponse, mediasResultToVariantMap, buildAboutRequest,
  buildVipRequest, buildUserMeRequest, parseAboutResponse, parseVipResponse,
  parseUserMeResponse, isOriginalMedia,
  qualityRank, buildMkdirRequest, parseCreateFolderResponse, buildRenameRequest, buildBatchMoveRequest,
  buildBatchCopyRequest, buildStarRequest, buildBatchStarRequest, buildBatchTrashRequest,
  buildBatchUntrashRequest, buildBatchDeleteRequest, buildOfflineAddRequest,
  buildListTasksRequest, buildDeleteTaskRequest, parseOfflineAddResponse,
  parseTaskListResponse, buildShareCreateRequest, buildShareListRequest,
  buildShareBatchDeleteRequest, buildShareUpdateRequest, buildShareGetRequest, buildShareSaveRequest,
  buildDecompressListRequest, buildDecompressStartRequest, buildDecompressProgressRequest,
  parseDecompressListResponse, parseDecompressProgressResponse,
  extractShareIdFromLink, extractSharePassCodeFromLink,
  buildPhraseQueryRequest, buildPhraseInfoRequest, buildPhraseCreateRequest, buildPhraseUpdateRequest,
  parsePhraseShareResponse, parsePhraseStatusResponse,
  parseShareCreateResponse, parseShareListResponse,
}
