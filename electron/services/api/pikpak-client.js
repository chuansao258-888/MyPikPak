'use strict'

// Port of src/api/PikPakClient.cpp orchestration. Uses fetch + async/await in
// place of QNetworkAccessManager + signals. The pure request/parse shapes live
// in pikpak-helpers.js (golden-vector tested). This class wires auth refresh
// and the shield/captcha retry loop, then fans out to the helpers.

const oauth = require('./oauth')
const helpers = require('./pikpak-helpers')
const { looksLikeCaptchaError, jsonErrorReason } = helpers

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

class PikPakClient {
// auth: AuthManager instance. store: optional TokenStore (Phase 3 wires real).
// options.fetch: HTTP transport — defaults to globalThis.fetch. services/index.js
// injects Electron's net.fetch so requests honor the system proxy (critical for
// users who reach PikPak through a proxy); Node's built-in undici fetch ignores it.
constructor(auth, store, options = {}) {
  this._auth = auth
  this._store = store || null
  // Lazily resolved: an injected fetch (production = Electron net.fetch)
  // wins; otherwise fall back to globalThis.fetch at call time so tests that
  // stub global.fetch after construction still work.
  this._fetch = options.fetch || null
  this._lastUser = ''
  this._lastPass = ''
  this._fileSearchProvider = null
  this._oauthState = ''
  this._oauthRedirectUri = ''
  this._oauthProviderId = ''
}

  setFileSearchProvider(fn) {
    this._fileSearchProvider = fn
  }

  // --- login (password grant) ---
  async login(user, pass) {
    if (!this._auth) throw new Error('auth manager not wired')
    const deviceId = this._auth.deviceId
    const ts = String(Date.now())
    const req = oauth.buildLoginRequest(user, pass, deviceId, ts)
    const headers = this._auth.applyAuth(req.headers)
    this._lastUser = user
    this._lastPass = pass
    const res = await this._http(req.url, { method: 'POST', headers, body: req.body })
    const raw = await res.text()
    let doc = null
    try {
      doc = JSON.parse(raw)
    } catch {
      /* keep null */
    }
    // Captcha-required path: surface a structured error so the caller can drive
    // the shield/captcha init flow (Phase 1.5 wires the retry at the IPC layer).
    if (!res.ok && doc && (doc.error_code === 'captcha_required' ||
        JSON.stringify(doc).toLowerCase().includes('captcha'))) {
      const err = new Error('captcha_required')
      err.code = 'captcha_required'
      err.body = doc
      throw err
    }
    if (!res.ok) {
      const reason = jsonErrorReason(doc) || `HTTP ${res.status}`
      throw new Error(`HTTP ${res.status}: login failed: ${reason}`)
    }
    if (!doc || !doc.access_token) throw new Error('login response missing access_token')
    this._applyTokenSet(doc)
    return doc
  }

  // --- Google provider login (convenience wrapper over the generic flow) ---
  async startGoogleLogin() {
    return this.startProviderLogin(oauth.oAuthProviderId)
  }

  // Generic provider login. Google and Apple share one backend flow; the
  // providerId is the domain string from HANDOFF.md ("google.com"/"apple.com").
  // A bare "google"/"apple" makes provider/uri return 500 "Provider find error".
  async startProviderLogin(providerId) {
    if (!this._auth) throw new Error('auth manager not wired')
    if (!providerId) throw new Error('provider id is empty')
    this._oauthState = oauth.generateState()
    this._oauthRedirectUri = oauth.oAuthRedirectUri
    this._oauthProviderId = providerId
    const req = oauth.buildProviderUriRequest({
      providerId,
      redirectUri: this._oauthRedirectUri,
      state: this._oauthState,
    })
    const headers = this._auth.applyAuth(req.headers)
    const res = await this._http(req.url, { method: 'GET', headers })
    const raw = await res.text()
    const doc = parseJson(raw)
    if (!res.ok) {
      const reason = jsonErrorReason(doc) || `HTTP ${res.status}`
      throw new Error(`HTTP ${res.status}: provider/uri failed: ${reason}`)
    }
    if (!doc || typeof doc.uri !== 'string' || !doc.uri) {
      throw new Error('provider/uri response missing uri')
    }
    return {
      uri: doc.uri,
      redirectUri: this._oauthRedirectUri,
      signoutUri: typeof doc.signout_uri === 'string' ? doc.signout_uri : '',
    }
  }

  async completeGoogleLogin(redirectUrl) {
    return this.completeProviderLogin(redirectUrl)
  }

  async completeProviderLogin(redirectUrl) {
    if (!this._oauthState) {
      throw new Error('no provider login in progress')
    }
    const providerCode = oauth.extractProviderCode(redirectUrl, this._oauthState)
    if (!providerCode) {
      throw new Error('could not extract provider code from redirect')
    }

    const tokenReq = oauth.buildProviderTokenRequest({
      providerCode,
      providerId: this._oauthProviderId || oauth.oAuthProviderId,
      redirectUri: this._oauthRedirectUri || oauth.oAuthRedirectUri,
    })
    const tokenDoc = await this._fetchJson(tokenReq, 'provider/token')
    if (tokenDoc.access_token && tokenDoc.refresh_token) {
      this._applyTokenSet(tokenDoc)
      this._clearOAuthState()
      return { signedIn: true }
    }

    const providerToken = typeof tokenDoc.provider_token === 'string' ? tokenDoc.provider_token : ''
    if (!providerToken) {
      throw new Error('provider/token response missing access_token or provider_token')
    }
    const signInReq = oauth.buildSignInWithProviderRequest(providerToken)
    const signInDoc = await this._fetchJson(signInReq, 'signin/with/provider')
    if (!signInDoc.access_token || !signInDoc.refresh_token) {
      throw new Error('signin/with/provider response missing tokens')
    }
    this._applyTokenSet(signInDoc)
    this._clearOAuthState()
    return { signedIn: true }
  }

  async startQrLogin() {
    const doc = await this._fetchPublicJson(oauth.buildDeviceCodeRequest(), 'device/code')
    const deviceCode = typeof doc.device_code === 'string' ? doc.device_code : ''
    const userCode = typeof doc.user_code === 'string' ? doc.user_code : ''
    const verificationUrl = typeof doc.verification_url === 'string' ? doc.verification_url : ''
    const verificationUriComplete = typeof doc.verification_uri_complete === 'string' ? doc.verification_uri_complete : ''
    if (!deviceCode || !userCode || (!verificationUrl && !verificationUriComplete)) {
      throw new Error('device/code response missing qr login fields')
    }
    return {
      deviceCode,
      userCode,
      expiresIn: Number(doc.expires_in || 300),
      interval: Number(doc.interval || 2),
      verificationUrl,
      verificationUriComplete,
    }
  }

  async pollQrLogin(deviceCode) {
    if (!deviceCode) throw new Error('device code is empty')
    const request = oauth.buildDeviceTokenRequest(deviceCode)
    const res = await this._http(request.url, { method: request.method, headers: request.headers || {}, body: request.body })
    const raw = await res.text()
    const doc = parseJson(raw)
    if (!doc) {
      throw new Error(`HTTP ${res.status}: device token malformed response (not JSON)`)
    }
    if (!res.ok) {
      if (doc.error === 'authorization_pending' || doc.error_code === 4050) {
        return { signedIn: false, pending: true, reason: 'authorization_pending' }
      }
      if (doc.error === 'slow_down') {
        return { signedIn: false, pending: true, slowDown: true, reason: 'slow_down' }
      }
      const reason = jsonErrorReason(doc) || `HTTP ${res.status}`
      throw new Error(`HTTP ${res.status}: device token failed: ${reason}`)
    }
    if (!doc.access_token || !doc.refresh_token) {
      throw new Error('device token response missing tokens')
    }
    this._applyTokenSet(doc)
    return { signedIn: true, pending: false }
  }

  // Resolve the HTTP transport: an injected fetch (production = Electron
  // net.fetch, honors system proxy) wins; otherwise globalThis.fetch is read
  // at call time so tests that stub global.fetch after construction still work.
  _http(url, opts) {
    return (this._fetch || globalThis.fetch)(url, opts)
  }

  async _fetchJson(request, operation) {
    const headers = this._auth ? this._auth.applyAuth(request.headers || {}) : (request.headers || {})
    const res = await this._http(request.url, { method: request.method || 'GET', headers, body: request.body })
    const raw = await res.text()
    const doc = parseJson(raw)
    if (!doc) {
      throw new Error(`HTTP ${res.status}: ${operation} malformed response (not JSON)`)
    }
    if (!res.ok) {
      const reason = jsonErrorReason(doc) || `HTTP ${res.status}`
      throw new Error(`HTTP ${res.status}: ${operation} failed: ${reason}`)
    }
    return doc
  }

  async _fetchPublicJson(request, operation) {
    const res = await this._http(request.url, {
      method: request.method || 'GET',
      headers: request.headers || {},
      body: request.body,
    })
    const raw = await res.text()
    const doc = parseJson(raw)
    if (!doc) {
      throw new Error(`HTTP ${res.status}: ${operation} malformed response (not JSON)`)
    }
    if (!res.ok) {
      const reason = jsonErrorReason(doc) || `HTTP ${res.status}`
      throw new Error(`HTTP ${res.status}: ${operation} failed: ${reason}`)
    }
    return doc
  }

  _clearOAuthState() {
    this._oauthState = ''
    this._oauthRedirectUri = ''
    this._oauthProviderId = ''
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
    if (this._store) this._store.save(set)
    return set
  }

  // Ensure a valid access token, refreshing once if necessary.
  async _ensureAuthed() {
    if (this._auth.hasValidAccessToken()) return
    if (this._auth.isRefreshExpired()) throw new Error('not signed in')
    await this._auth.refresh()
  }

  // Run a GET against the drive, retrying once after a captcha challenge.
  // captchaAction identifies the shield action for the retry.
  async _driveGet(operation, request, captchaAction, { retriedAfterCaptcha = false } = {}) {
    await this._ensureAuthed()
    const headers = this._auth.applyAuth(request.headers || {})
    const res = await this._http(request.url, { method: 'GET', headers })
    const raw = await res.text()
    if (!res.ok) {
      let doc = null
      try {
        doc = JSON.parse(raw)
      } catch {
        /* keep null */
      }
      if (!retriedAfterCaptcha && looksLikeCaptchaError(doc, raw)) {
        this._auth.setCaptchaToken('')
        await this._auth.requestCaptchaToken(captchaAction)
        return this._driveGet(operation, request, captchaAction, { retriedAfterCaptcha: true })
      }
      const reason = jsonErrorReason(doc) || `HTTP ${res.status}`
      throw new Error(`HTTP ${res.status}: ${operation} failed: ${reason}`)
    }
    return raw
  }

  // Run a mutation (POST/PATCH/DELETE), retrying once after a captcha challenge.
  async _driveMutation(operation, request, { retriedAfterCaptcha = false } = {}) {
    await this._ensureAuthed()
    const headers = this._auth.applyAuth(request.headers || {})
    const res = await this._http(request.url, { method: request.method, headers, body: request.body })
    const raw = await res.text()
    if (!res.ok) {
      let doc = null
      try {
        doc = JSON.parse(raw)
      } catch {
        /* keep null */
      }
      if (!retriedAfterCaptcha && looksLikeCaptchaError(doc, raw)) {
        this._auth.setCaptchaToken('')
        await this._auth.requestCaptchaToken(captchaActionForMutation(request))
        return this._driveMutation(operation, request, { retriedAfterCaptcha: true })
      }
      const reason = jsonErrorReason(doc) || `HTTP ${res.status}`
      throw new Error(`HTTP ${res.status}: ${operation} failed: ${reason}`)
    }
    return raw
  }

  // --- browse ---
  async listFiles(parentId = '', pageToken = '') {
    const raw = await this._driveGet('listFiles', helpers.buildListFilesRequest(parentId, pageToken), 'GET:/drive/v1/files')
    return helpers.parseFileListResponse(raw)
  }

  async listTrash(pageToken = '') {
    const raw = await this._driveGet('listTrash', helpers.buildListTrashRequest(pageToken), 'GET:/drive/v1/files')
    return helpers.parseFileListResponse(raw)
  }

  // Local search via the injected FileIndexDb provider (Phase 3); falls back to
  // a no-op error when no provider is wired.
  async search(keywords, limit = 100, offset = 0) {
    if (!this._fileSearchProvider) throw new Error('search provider not configured')
    const error = { value: '' }
    const files = this._fileSearchProvider(keywords, limit, offset, error)
    if (error.value) throw new Error(error.value)
    return { files, nextPageToken: '' }
  }

  // --- file operations ---
  async createFolder(name, parentId) {
    await this._driveMutation('mkdir', helpers.buildMkdirRequest(name, parentId))
    return { operation: 'mkdir', parentId }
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

  // --- offline tasks ---
  async offlineAdd(url, parentId) {
    await this._driveMutation('offlineAdd', helpers.buildOfflineAddRequest(url, parentId))
    return { operation: 'offlineAdd', parentId }
  }
  async listTasks() {
    const raw = await this._driveGet('listTasks', helpers.buildListTasksRequest(), 'GET:/drive/v1/tasks')
    return helpers.parseTaskListResponse(raw)
  }
  async deleteTask(taskId) {
    await this._driveMutation('deleteTask', helpers.buildDeleteTaskRequest(taskId))
    return { operation: 'deleteTask', parentId: '' }
  }
  async clearTasks() {
    await this._driveMutation('clearTasks', helpers.buildClearTasksRequest())
    return { operation: 'clearTasks', parentId: '' }
  }

  // --- sharing ---
  async shareCreate(fileIds, passCode, expireDays) {
    const raw = await this._driveMutation('shareCreate', helpers.buildShareCreateRequest(fileIds, passCode, expireDays))
    return helpers.parseShareCreateResponse(raw)
  }
  async shareList() {
    let raw
    try {
      raw = await this._driveGet('shareList', helpers.buildShareListRequest(), 'GET:/drive/v1/share')
    } catch (err) {
      if (!err || !/^HTTP 400: shareList failed:/.test(err.message || '')) throw err
      raw = await this._driveGet('shareList', helpers.buildShareListRequest({ includeLimit: false }), 'GET:/drive/v1/share')
    }
    return helpers.parseShareListResponse(raw)
  }
  async shareBatchDelete(ids) {
    await this._driveMutation('shareBatchDelete', helpers.buildShareBatchDeleteRequest(ids))
    return { operation: 'shareBatchDelete', parentId: '' }
  }
  async shareGet(shareId, passCode) {
    const raw = await this._driveGet('shareGet', helpers.buildShareGetRequest(shareId, passCode), 'GET:/drive/v1/share')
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

module.exports = { PikPakClient, captchaActionForMutation }
