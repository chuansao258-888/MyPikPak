'use strict'

// Domain endpoint orchestration and response parsing. Authentication recovery,
// captcha replay, failover, and headers belong to PikPakApiTransport.

const oauth = require('./oauth')
const helpers = require('./pikpak-helpers')
const { createHash } = require('node:crypto')
const { ApiError, PikPakApiTransport, sanitizeErrorReason } = require('./pikpak-api-transport')

const ACTIVE_TASK_PHASES = Object.freeze([
  'PHASE_TYPE_UNKNOW',
  'PHASE_TYPE_PENDING',
  'PHASE_TYPE_RUNNING',
  'PHASE_TYPE_PAUSED',
  'PHASE_TYPE_ERROR',
])
const COMPLETED_TASK_PHASES = Object.freeze(['PHASE_TYPE_COMPLETE'])

// The captcha action for a mutation is "METHOD:URL_PATH" (e.g. "POST:/drive/v1/files").
function captchaActionForMutation(request) {
  let path = ''
  try {
    path = new URL(request.url).pathname
  } catch {
    path = request.url
  }
  return `${request.method}:${path}`
}

function parseJson(raw) {
  try {
    return JSON.parse(raw)
  } catch {
    return null
  }
}

function normalizedBatchIds(ids) {
  if (!Array.isArray(ids)) throw new Error('batch ids must be an array')
  const out = []
  const seen = new Set()
  for (const value of ids) {
    const id = String(value || '').trim()
    if (!id || seen.has(id)) continue
    seen.add(id)
    out.push(id)
  }
  if (!out.length) throw new Error('batch ids must not be empty')
  return out
}

function batchResult(ids, raw) {
  const doc = raw && typeof raw === 'object' ? raw : parseJson(raw)
  const root = doc && typeof doc === 'object' && doc.data && typeof doc.data === 'object' ? doc.data : doc
  const failedIds = Array.isArray(root && root.failedIds)
    ? root.failedIds.map((id) => String(id || '').trim()).filter((id) => ids.includes(id))
    : []
  const succeededValue = Number(root && root.succeeded)
  const succeeded = Number.isInteger(succeededValue) && succeededValue >= 0 && succeededValue <= ids.length
    ? succeededValue
    : ids.length - failedIds.length
  const uniqueFailedIds = [...new Set(failedIds)]
  return {
    requested: ids.length,
    succeeded: Math.max(0, Math.min(succeeded, ids.length - uniqueFailedIds.length)),
    failedIds: uniqueFailedIds,
  }
}

class PikPakClient {
// auth: AuthManager instance. store: optional TokenStore.
// services/index.js injects Electron net.fetch so API calls honor system proxy.
constructor(auth, store, options = {}) {
  this._auth = auth
  this._transport = options.transport || new PikPakApiTransport(auth, {
    fetch: options.fetch || null,
    captchaCoordinator: options.captchaCoordinator || null,
  })
  this._oauthAttempts = new Map()
  if (auth && typeof auth.onSessionChanged === 'function') {
    auth.onSessionChanged(() => this.clearOAuthAttempts())
  }
}

  // --- password login ---
  async login(user, pass) {
    if (!this._auth) throw new Error('auth manager not wired')
    const normalizedUser = String(user || '').trim()
    const password = String(pass || '')
    if (!normalizedUser) throw clientError('account is empty', 'login_account_empty')
    if (!password) throw clientError('password is empty', 'login_password_empty')
    const expectedEpoch = this._auth.authEpoch
    const req = oauth.buildLoginRequest(normalizedUser, password)
    const raw = await this._transport.request({
      ...req,
      operation: 'login',
      authenticated: false,
      captchaAction: 'POST:/v1/auth/signin',
      captchaUserId: '',
      captchaMeta: oauth.captchaMetaForAccount(normalizedUser),
      accountId: accountKey(normalizedUser),
    })
    const doc = parseJson(raw)
    if (!doc || !doc.access_token) throw new Error('login response missing access_token')
    this._assertAuthEpoch(expectedEpoch)
    this._applyTokenSet(doc)
    return doc
  }

  // --- Google provider login (convenience wrapper over the generic flow) ---
  async startGoogleLogin() {
    return this.startProviderLogin('google')
  }

  async startProviderLogin(methodKey) {
    if (!this._auth) throw new Error('auth manager not wired')
    const profile = oauth.providerProfile(methodKey)
    if (!profile) throw clientError('provider login method is unsupported', 'oauth_provider_unsupported')
    const attemptId = oauth.generateState()
    const state = oauth.generateState()
    const attempt = {
      state,
      statePayload: oauth.buildProviderStatePayload(state, oauth.oAuthRedirectUri),
      redirectUri: oauth.oAuthRedirectUri,
      profile,
      inProgress: false,
    }
    this._oauthAttempts.set(attemptId, attempt)
    const req = oauth.buildProviderUriRequest({
      providerId: profile.providerId,
      redirectUri: attempt.redirectUri,
      state: attempt.statePayload,
    })
    let doc
    try {
      doc = await this._fetchJson(req, 'provider/uri', false)
      this._assertOAuthAttemptActive(attemptId, attempt)
    } catch (error) {
      this._oauthAttempts.delete(attemptId)
      throw error
    }
    if (!doc || typeof doc.uri !== 'string' || !doc.uri) {
      this._oauthAttempts.delete(attemptId)
      throw new Error('provider/uri response missing uri')
    }
    return {
      attemptId,
      uri: doc.uri,
      redirectUri: attempt.redirectUri,
      signoutUri: typeof doc.signout_uri === 'string' ? doc.signout_uri : '',
      title: `${profile.label} Login`,
    }
  }

  async completeGoogleLogin(redirectUrl, attemptId) {
    return this.completeProviderLogin(redirectUrl, attemptId)
  }

  async completeProviderLogin(redirectUrl, attemptId) {
    const resolvedId = this._resolveOAuthAttemptId(attemptId)
    const attempt = resolvedId && this._oauthAttempts.get(resolvedId)
    if (!attempt) {
      throw clientError('no provider login in progress', 'oauth_attempt_missing')
    }
    if (attempt.inProgress) {
      throw clientError('provider login completion already in progress', 'oauth_completion_in_progress')
    }
    const callback = oauth.parseProviderCallback(redirectUrl, {
      profile: attempt.profile,
      statePayload: attempt.statePayload,
      redirectUri: attempt.redirectUri,
    })
    if (!callback.ok) {
      if (callback.code !== 'oauth_state_mismatch') this._oauthAttempts.delete(resolvedId)
      throw clientError(callback.reason, callback.code)
    }
    attempt.inProgress = true

    try {
      const tokenReq = oauth.buildProviderTokenRequest({
        providerCode: callback.providerCode,
        providerIdToken: callback.providerIdToken,
        providerId: attempt.profile.providerId,
        redirectUri: attempt.redirectUri,
      })
      const tokenDoc = await this._fetchJson(tokenReq, 'provider/token', false)
      this._assertOAuthAttemptActive(resolvedId, attempt)
      if (tokenDoc.access_token && tokenDoc.refresh_token) {
        this._applyTokenSet(tokenDoc)
        this._oauthAttempts.delete(resolvedId)
        return { signedIn: true }
      }

      const providerToken = typeof tokenDoc.provider_token === 'string' ? tokenDoc.provider_token : ''
      if (!providerToken) {
        throw new Error('provider/token response missing access_token or provider_token')
      }
      const signInReq = oauth.buildSignInWithProviderRequest(providerToken)
      const signInDoc = await this._fetchJson(signInReq, 'signin/with/provider', false)
      this._assertOAuthAttemptActive(resolvedId, attempt)
      if (!signInDoc.access_token || !signInDoc.refresh_token) {
        throw new Error('signin/with/provider response missing tokens')
      }
      this._applyTokenSet(signInDoc)
      this._oauthAttempts.delete(resolvedId)
      return { signedIn: true }
    } catch (error) {
      if (this._oauthAttempts.get(resolvedId) === attempt) attempt.inProgress = false
      throw error
    }
  }

  async startQrLogin(expectedEpoch = this._auth.authEpoch) {
    const doc = await this._fetchPublicJson(oauth.buildDeviceCodeRequest(), 'device/code')
    this._assertAuthEpoch(expectedEpoch)
    const deviceCode = typeof doc.device_code === 'string' ? doc.device_code : ''
    const userCode = typeof doc.user_code === 'string' ? doc.user_code : ''
    const verificationUrl = typeof doc.verification_url === 'string' ? doc.verification_url : ''
    const verificationUriComplete = typeof doc.verification_uri_complete === 'string' ? doc.verification_uri_complete : ''
    const shortUriComplete = typeof doc.short_uri_complete === 'string' ? doc.short_uri_complete : ''
    if (!deviceCode || !userCode || (!shortUriComplete && !verificationUrl && !verificationUriComplete)) {
      throw new Error('device/code response missing qr login fields')
    }
    return {
      deviceCode,
      userCode,
      expiresIn: Number(doc.expires_in || 300),
      interval: Number(doc.interval || 2),
      verificationUrl,
      verificationUriComplete,
      shortUriComplete,
    }
  }

  async pollQrLogin(deviceCode, expectedEpoch = this._auth.authEpoch, beforeCommit = null) {
    if (!deviceCode) throw new Error('device code is empty')
    const request = oauth.buildDeviceTokenRequest(deviceCode)
    const response = await this._transport.request({
      ...request,
      operation: 'device token',
      authenticated: false,
      captcha: false,
      passthroughStatuses: [400],
      returnResponse: true,
    })
    const raw = response.raw
    const doc = parseJson(raw)
    this._assertAuthEpoch(expectedEpoch)
    if (!doc) {
      throw new Error(`HTTP ${response.status}: device token malformed response (not JSON)`)
    }
    if (!response.ok) {
      if (doc.error === 'authorization_pending' || doc.error_code === 4050) {
        return { signedIn: false, pending: true, reason: 'authorization_pending' }
      }
      if (doc.error === 'slow_down') {
        return { signedIn: false, pending: true, slowDown: true, reason: 'slow_down' }
      }
      throw new ApiError(
        `HTTP ${response.status}: device token failed: ${sanitizeErrorReason(helpers.jsonErrorReason(doc), `HTTP ${response.status}`)}`,
        `api_http_${response.status}`,
        response.status
      )
    }
    if (!doc.access_token || !doc.refresh_token) {
      throw new Error('device token response missing tokens')
    }
    if (typeof beforeCommit === 'function') beforeCommit()
    this._applyTokenSet(doc)
    return { signedIn: true, pending: false }
  }

  async _fetchJson(request, operation, authenticated = false) {
    const raw = await this._transport.request({ ...request, operation, authenticated })
    const doc = parseJson(raw)
    if (!doc) {
      throw new Error(`${operation} malformed response (not JSON)`)
    }
    return doc
  }

  async _fetchPublicJson(request, operation) {
    return this._fetchJson(request, operation, false)
  }

  _resolveOAuthAttemptId(attemptId) {
    if (attemptId) return this._oauthAttempts.has(attemptId) ? attemptId : ''
    return this._oauthAttempts.size === 1 ? this._oauthAttempts.keys().next().value : ''
  }

  cancelProviderLogin(attemptId) {
    const resolvedId = this._resolveOAuthAttemptId(attemptId)
    if (!resolvedId) return false
    return this._oauthAttempts.delete(resolvedId)
  }

  clearOAuthAttempts() {
    this._oauthAttempts.clear()
  }

  _assertAuthEpoch(expectedEpoch) {
    if (!this._auth || this._auth.authEpoch !== expectedEpoch) {
      throw clientError('auth session changed', 'auth_session_changed')
    }
  }

  _assertOAuthAttemptActive(attemptId, attempt) {
    if (!attemptId || this._oauthAttempts.get(attemptId) !== attempt) {
      throw clientError('auth session changed', 'auth_session_changed')
    }
  }

  // Persist the freshly-issued token set into auth + store.
  _applyTokenSet(doc) {
    const nowSecs = Math.floor(Date.now() / 1000)
    const expiresIn = Number(doc.expires_in) || 3600
    const refreshExpiresIn = Number(doc.refresh_token_expires_in) || 0
    const set = {
      access: doc.access_token,
      refresh: doc.refresh_token || '',
      accessExpiresAt: nowSecs + expiresIn,
      refreshExpiresAt: refreshExpiresIn > 0 ? nowSecs + refreshExpiresIn : 0,
    }
    this._auth.setTokens(set)
    return set
  }

  async _driveGet(operation, request, captchaAction, options = {}) {
    return this._transport.request({
      ...request,
      method: 'GET',
      operation,
      captchaAction,
      signal: options.signal,
      expectedAuthEpoch: options.expectedAuthEpoch,
    })
  }

  async _driveMutation(operation, request, options = {}) {
    return this._transport.request({
      ...request,
      operation,
      captchaAction: captchaActionForMutation(request),
      expectedAuthEpoch: options.expectedAuthEpoch,
      signal: options.signal,
    })
  }

  async requestUploadProbe(request, signalOrOptions = {}) {
    const options = signalOrOptions && typeof signalOrOptions === 'object' &&
      Object.prototype.hasOwnProperty.call(signalOrOptions, 'signal')
      ? signalOrOptions
      : { signal: signalOrOptions }
    const descriptor = {
      ...request,
      signal: options.signal,
      operation: 'uploadProbe',
      captchaAction: 'POST:/drive/v1/files',
    }
    if (options.expectedAuthEpoch !== undefined) {
      descriptor.expectedAuthEpoch = options.expectedAuthEpoch
    }
    return this._transport.request(descriptor)
  }

  // --- browse ---
  async listFiles(parentId = '', pageToken = '', options = {}) {
    const raw = await this._driveGet(
      'listFiles',
      helpers.buildListFilesRequest(parentId, pageToken, options),
      'GET:/drive/v1/files',
      options
    )
    return helpers.parseFileListResponse(raw)
  }

  async searchFiles(keyword, filters = {}, pageToken = '', options = {}) {
    const raw = await this._driveGet('searchFiles', helpers.buildSearchFilesRequest(keyword, filters, pageToken), 'GET:/drive/v1/files', options)
    return helpers.parseFileListResponse(raw)
  }

  async listTrash(pageToken = '') {
    const raw = await this._driveGet('listTrash', helpers.buildListTrashRequest(pageToken), 'GET:/drive/v1/files')
    return helpers.parseFileListResponse(raw)
  }

  async getFileDetail(fileId, options = {}) {
    const raw = await this._driveGet('fileDetail', helpers.buildFileDetailRequest(fileId), 'GET:/drive/v1/files', options)
    const parsed = helpers.parseFileDetailResponse(raw)
    if (!parsed.ok) throw clientError('file detail response malformed', 'file_detail_response_malformed')
    return parsed.value
  }

  // --- file operations ---
  async createFolder(name, parentId, options = {}) {
    const raw = await this._driveMutation('mkdir', helpers.buildMkdirRequest(name, parentId), options)
    const parsed = helpers.parseCreateFolderResponse(raw)
    if (!parsed.ok) throw clientError('mkdir response malformed', 'mkdir_response_malformed')
    return { operation: 'mkdir', id: parsed.id, parentId }
  }
  async renameFile(fileId, name) {
    await this._driveMutation('rename', helpers.buildRenameRequest(fileId, name))
    return { operation: 'rename', parentId: '' }
  }
  async moveFile(fileId, toParentId) {
    await this._driveMutation('move', helpers.buildBatchMoveRequest([fileId], toParentId))
    return { operation: 'move', parentId: toParentId }
  }
  async copyFile(fileId, toParentId) {
    await this._driveMutation('copy', helpers.buildBatchCopyRequest([fileId], toParentId))
    return { operation: 'copy', parentId: toParentId }
  }
  async starFile(fileId, starred) {
    await this._driveMutation('star', helpers.buildStarRequest(fileId, starred))
    return { operation: 'star', parentId: '' }
  }
  async trashFile(fileId) {
    await this._driveMutation('trash', helpers.buildBatchTrashRequest([fileId]))
    return { operation: 'trash', parentId: '' }
  }
  async restoreFiles(ids) {
    await this._driveMutation('untrash', helpers.buildBatchUntrashRequest(ids))
    return { operation: 'untrash', parentId: '' }
  }
  async deleteFiles(ids) {
    await this._driveMutation('delete', helpers.buildBatchDeleteRequest(ids))
    return { operation: 'delete', parentId: '' }
  }
  async batchMove(ids, toParentId) {
    const normalized = normalizedBatchIds(ids)
    const raw = await this._driveMutation('batchMove', helpers.buildBatchMoveRequest(normalized, toParentId))
    return batchResult(normalized, raw)
  }
  async batchCopy(ids, toParentId) {
    const normalized = normalizedBatchIds(ids)
    const raw = await this._driveMutation('batchCopy', helpers.buildBatchCopyRequest(normalized, toParentId))
    return batchResult(normalized, raw)
  }
  async batchStar(ids, starred) {
    const normalized = normalizedBatchIds(ids)
    const raw = await this._driveMutation('batchStar', helpers.buildBatchStarRequest(normalized, starred))
    return batchResult(normalized, raw)
  }
  async batchTrash(ids) {
    const normalized = normalizedBatchIds(ids)
    const raw = await this._driveMutation('batchTrash', helpers.buildBatchTrashRequest(normalized))
    return batchResult(normalized, raw)
  }
  async batchUntrash(ids) {
    const normalized = normalizedBatchIds(ids)
    const raw = await this._driveMutation('batchUntrash', helpers.buildBatchUntrashRequest(normalized))
    return batchResult(normalized, raw)
  }
  async batchDelete(ids) {
    const normalized = normalizedBatchIds(ids)
    const raw = await this._driveMutation('batchDelete', helpers.buildBatchDeleteRequest(normalized))
    return batchResult(normalized, raw)
  }

  // --- offline tasks ---
  async offlineAdd(url, parentId, options = {}) {
    const raw = await this._driveMutation(
      'offlineAdd',
      helpers.buildOfflineAddRequest(url, parentId, options),
      options
    )
    const parsed = helpers.parseOfflineAddResponse(raw)
    if (!parsed.ok) throw clientError('offline create response is malformed', 'offline_create_malformed')
    return { taskId: parsed.taskId, fileId: parsed.fileId }
  }
  async listTasks() {
    const expectedAuthEpoch = this._auth ? this._auth.authEpoch : undefined
    const options = { expectedAuthEpoch }
    const active = await this._listTaskPass(ACTIVE_TASK_PHASES, options)
    const completed = await this._listTaskPass(COMPLETED_TASK_PHASES, options)
    const seenIds = new Set()
    const tasks = []
    for (const task of [...active, ...completed]) {
      if (!task.id || seenIds.has(task.id)) continue
      seenIds.add(task.id)
      tasks.push(task)
    }
    return { tasks }
  }
  async listActiveTasks() {
    const expectedAuthEpoch = this._auth ? this._auth.authEpoch : undefined
    const active = await this._listTaskPass(ACTIVE_TASK_PHASES, { expectedAuthEpoch })
    const seenIds = new Set()
    return {
      tasks: active.filter((task) => {
        if (!task.id || seenIds.has(task.id)) return false
        seenIds.add(task.id)
        return true
      }),
    }
  }
  async deleteTask(taskId, options = {}) {
    const id = String(taskId || '').trim()
    if (!id) throw clientError('task id is empty', 'offline_task_id_empty')
    const expectedAuthEpoch = this._auth ? this._auth.authEpoch : undefined
    const deleteFiles = options && options.deleteFiles === true
    await this._driveMutation(
      'deleteTask',
      helpers.buildDeleteTaskRequest(id, { deleteFiles }),
      { expectedAuthEpoch }
    )
    return { deleted: 1 }
  }
  async clearTasks() {
    const expectedAuthEpoch = this._auth ? this._auth.authEpoch : undefined
    const completed = await this._listTaskPass(COMPLETED_TASK_PHASES, { expectedAuthEpoch })
    const ids = [...new Set(completed
      .filter((task) => COMPLETED_TASK_PHASES.includes(String(task.phase || '')))
      .map((task) => task.id)
      .filter(Boolean))]
    for (let offset = 0; offset < ids.length; offset += 50) {
      await this._driveMutation(
        'clearTasks',
        helpers.buildDeleteTaskRequest(ids.slice(offset, offset + 50)),
        { expectedAuthEpoch }
      )
    }
    return { deleted: ids.length, chunks: Math.ceil(ids.length / 50) }
  }

  async _listTaskPass(phases, options = {}) {
    const tasks = []
    const seenTokens = new Set()
    let pageToken = ''
    for (let page = 0; page < 100; page++) {
      const raw = await this._driveGet(
        'listTasks',
        helpers.buildListTasksRequest(phases, pageToken),
        'GET:/drive/v1/tasks',
        options
      )
      const parsed = helpers.parseTaskListResponse(raw)
      if (!parsed.ok) throw clientError('task list response is malformed', 'offline_task_list_malformed')
      tasks.push(...parsed.tasks)
      const nextPageToken = String(parsed.nextPageToken || '').trim()
      if (!nextPageToken) return tasks
      if (seenTokens.has(nextPageToken)) {
        throw clientError('task list page token repeated', 'offline_task_list_cycle')
      }
      seenTokens.add(nextPageToken)
      pageToken = nextPageToken
    }
    throw clientError('task list page limit exceeded', 'offline_task_list_page_limit')
  }

  // --- sharing ---
  async shareCreate(fileIds, passCode, expireDays) {
    const raw = await this._driveMutation('shareCreate', helpers.buildShareCreateRequest(fileIds, passCode, expireDays))
    return helpers.parseShareCreateResponse(raw)
  }
  async phraseQuery(shareCode) {
    let raw
    try {
      raw = await this._driveGet('phraseQuery', helpers.buildPhraseQueryRequest(shareCode), 'GET:/phrase/v1/content/list')
    } catch (error) {
      if (error && (error.status === 404 || error.status === 405)) throw clientError('phrase endpoint unsupported', 'phrase_unsupported')
      throw error
    }
    const parsed = helpers.parsePhraseShareResponse(raw)
    if (!parsed.ok) throw clientError('phrase response contract unsupported', 'phrase_contract_unsupported')
    return parsed
  }
  async phraseCreate(fileIds, expireDays) {
    let raw
    try {
      raw = await this._driveMutation('phraseCreate', helpers.buildPhraseCreateRequest(fileIds, expireDays))
    } catch (error) {
      if (error && (error.status === 404 || error.status === 405)) throw clientError('phrase endpoint unsupported', 'phrase_unsupported')
      throw error
    }
    const parsed = helpers.parsePhraseShareResponse(raw)
    if (!parsed.ok) throw clientError('phrase response contract unsupported', 'phrase_contract_unsupported')
    return parsed
  }
  async shareList() {
    try {
      return await this._shareListFromEndpoint(false)
    } catch (err) {
      if (!err || (err.status !== 404 && err.status !== 405)) throw err
      return this._shareListFromEndpoint(true)
    }
  }
  async _shareListFromEndpoint(legacy) {
    const shares = []
    const seenIds = new Set()
    const seenPageTokens = new Set()
    let pageToken = ''
    for (let page = 0; page < 100; page++) {
      const request = helpers.buildShareListRequest(pageToken, { legacy })
      const raw = await this._driveGet(
        'shareList',
        request,
        legacy ? 'GET:/drive/v1/share' : 'GET:/drive/v1/share/list'
      )
      const parsed = helpers.parseShareListResponse(raw)
      if (!parsed.ok) throw clientError('owned share list response is malformed', 'share_list_malformed')
      for (const share of parsed.shares) {
        if (seenIds.has(share.id)) continue
        seenIds.add(share.id)
        shares.push(share)
      }
      const nextPageToken = String(parsed.nextPageToken || '').trim()
      if (!nextPageToken) return { ok: true, error: '', shares }
      if (seenPageTokens.has(nextPageToken)) {
        throw clientError('owned share list page cycle detected', 'share_list_page_cycle')
      }
      seenPageTokens.add(nextPageToken)
      pageToken = nextPageToken
    }
    throw clientError('owned share list page limit exceeded', 'share_list_page_limit')
  }
  async shareBatchDelete(ids) {
    await this._driveMutation('shareBatchDelete', helpers.buildShareBatchDeleteRequest(ids))
    return { operation: 'shareBatchDelete', parentId: '' }
  }
  async shareUpdate(shareId, passCode = '') {
    await this._driveMutation('shareUpdate', helpers.buildShareUpdateRequest(shareId, passCode))
    return { operation: 'shareUpdate', shareId: String(shareId || '') }
  }
  async decompressList(fileId, entryPath = '', options = {}) {
    const raw = await this._driveMutation('decompressList', helpers.buildDecompressListRequest(fileId, entryPath), options)
    const parsed = helpers.parseDecompressListResponse(raw); if (!parsed.ok) throw clientError('decompress list response malformed', 'decompress_response_malformed'); return parsed
  }
  async decompressStart(fileId, entryIndexes, destParentId, options = {}) {
    const raw = await this._driveMutation('decompressStart', helpers.buildDecompressStartRequest(fileId, entryIndexes, destParentId), options)
    const doc = parseJson(raw); const taskId = helpers.firstString(doc || {}, ['task_id', 'taskId']) || helpers.firstString(doc && doc.data || {}, ['task_id', 'taskId'])
    if (!taskId) throw clientError('decompress start response malformed', 'decompress_response_malformed'); return { taskId }
  }
  async decompressProgress(taskId, options = {}) {
    const raw = await this._driveGet('decompressProgress', helpers.buildDecompressProgressRequest(taskId), 'GET:/decompress/v1/progress', options)
    const parsed = helpers.parseDecompressProgressResponse(raw); if (!parsed.ok) throw clientError('decompress progress response malformed', 'decompress_response_malformed'); return parsed.value
  }
  async shareGet(shareId, passCode, pageToken = '') {
    const raw = await this._driveGet(
      'shareGet',
      helpers.buildShareGetRequest(shareId, passCode, pageToken),
      'GET:/drive/v1/share'
    )
    return helpers.parseFileListResponse(raw)
  }
  async shareSave(shareId, passCode, fileIds, destId) {
    await this._driveMutation('shareSave', helpers.buildShareSaveRequest(shareId, passCode, fileIds, destId))
    return { operation: 'shareSave', parentId: destId }
  }

  // --- account / media resolution ---
  async loadAccountInfo() {
    const errors = []
    let successCount = 0
    const account = await this._optionalAccountPart('account', helpers.buildUserMeRequest(), 'GET:/v1/user/me', helpers.parseUserMeResponse, errors)
    const about = await this._optionalAccountPart('about', helpers.buildAboutRequest(), 'GET:/drive/v1/about', helpers.parseAboutResponse, errors)
    const vip = await this._optionalAccountPart('vip', helpers.buildVipRequest(), 'GET:/drive/v1/privilege/vip', helpers.parseVipResponse, errors)
    if (account) successCount++
    if (about) successCount++
    if (vip) successCount++
    if (successCount === 0) throw new Error(errors[0] || 'account info failed')
    return {
      id: account && account.id || '',
      name: account && account.name || '',
      email: account && account.email || '',
      phoneNumber: account && account.phoneNumber || '',
      avatarUrl: account && account.avatarUrl || '',
      locale: account && account.locale || '',
      createdAt: account && account.createdAt || '',
      passwordUpdatedAt: account && account.passwordUpdatedAt || '',
      used: about && about.used || 0,
      total: about && about.total || 0,
      vipActive: !!(vip && vip.active),
      vipExpiresAt: vip && vip.expiresAt || '',
      vipType: vip && vip.type || '',
      vipStatus: vip && vip.status || '',
      partial: errors.length > 0,
      errors,
    }
  }

  async _optionalAccountPart(operation, request, captchaAction, parser, errors) {
    try {
      const raw = await this._driveGet(operation, request, captchaAction)
      const parsed = parser(raw)
      if (!parsed.ok) throw new Error(parsed.error || `${operation} failed`)
      return parsed
    } catch (err) {
      errors.push(`${operation}: ${err && err.message ? err.message : String(err)}`)
      return null
    }
  }

  async resolveFileUrl(fileId) {
    const raw = await this._driveGet('resolveFileUrl', helpers.buildDownloadUrlRequest(fileId), 'GET:/drive/v1/files')
    const r = helpers.parseFileUrlResponse(raw)
    if (!r.ok) throw new Error(r.error || 'no file url')
    return r.url
  }

  async getMedias(fileId) {
    const raw = await this._driveGet('medias', helpers.buildMediasRequest(fileId), `GET:/drive/v1/files/${fileId}/medias`)
    const r = helpers.parseMediasResponse(raw)
    if (!r.ok) throw new Error(r.error || 'no media urls')
    return helpers.mediasResultToVariantMap(r)
  }

  // refreshMedias forces a fresh captcha (clears the cached token first).
  async refreshMedias(fileId) {
    this._auth.setCaptchaToken('')
    return this.getMedias(fileId)
  }
}

module.exports = { PikPakClient, captchaActionForMutation, ACTIVE_TASK_PHASES, COMPLETED_TASK_PHASES }

function accountKey(user) {
  return createHash('sha256').update(String(user || '').trim().toLowerCase()).digest('hex')
}

function clientError(message, code) {
  const error = new Error(message)
  error.code = code
  return error
}
