'use strict'

const fs = require('node:fs')
const path = require('node:path')
const { chooseRemoteName } = require('./upload-name-policy')

const DEFAULT_LIMITS = Object.freeze({
  maxFiles: 10000,
  maxNodes: 20000,
  maxDepth: 64,
})
const ITEM_REJECTION_STATUSES = new Set([400, 409, 422])

class UploadSelectionError extends Error {
  constructor(message, code) {
    super(message)
    this.name = 'UploadSelectionError'
    this.code = code
  }
}

function createUploadSummary(kind) {
  return {
    kind: kind === 'files' || kind === 'folder' ? kind : '',
    canceled: false,
    selected: 0,
    discoveredFiles: 0,
    discoveredFolders: 0,
    createdFolders: 0,
    queuedFiles: 0,
    skippedEntries: 0,
    failedFiles: 0,
    failedFolders: 0,
    unattemptedFiles: 0,
    unattemptedFolders: 0,
    stopped: false,
    partial: false,
  }
}

function finalizeSummary(summary) {
  const succeeded = summary.createdFolders > 0 || summary.queuedFiles > 0
  const incomplete = summary.skippedEntries > 0 || summary.failedFiles > 0 ||
    summary.failedFolders > 0 || summary.unattemptedFiles > 0 ||
    summary.unattemptedFolders > 0 || summary.stopped
  summary.partial = !!(succeeded && incomplete)
  return summary
}

function errorResult(code, reason, summary) {
  return { ok: false, code, reason, summary: finalizeSummary(summary) }
}

function compareEntryNames(left, right) {
  const a = String(left && left.name || '')
  const b = String(right && right.name || '')
  const lowerA = a.toLowerCase()
  const lowerB = b.toLowerCase()
  if (lowerA < lowerB) return -1
  if (lowerA > lowerB) return 1
  if (a < b) return -1
  if (a > b) return 1
  return 0
}

function boundedLimits(value) {
  const source = value && typeof value === 'object' ? value : DEFAULT_LIMITS
  return {
    maxFiles: positiveLimit(source.maxFiles, DEFAULT_LIMITS.maxFiles),
    maxNodes: positiveLimit(source.maxNodes, DEFAULT_LIMITS.maxNodes),
    maxDepth: positiveLimit(source.maxDepth, DEFAULT_LIMITS.maxDepth),
  }
}

function positiveLimit(value, fallback) {
  const number = Number(value)
  return Number.isSafeInteger(number) && number >= 0 ? number : fallback
}

function validParentId(value) {
  const parentId = String(value == null ? '' : value).trim()
  if (parentId.length > 1024 || /[\x00-\x1f\x7f]/.test(parentId)) return null
  return parentId
}

function isItemRejection(error) {
  const status = Number(error && error.status)
  if (ITEM_REJECTION_STATUSES.has(status)) return true
  const match = /^api_http_(\d{3})$/.exec(String(error && error.code || ''))
  return !!(match && ITEM_REJECTION_STATUSES.has(Number(match[1])))
}

function safeFatal(error, fallbackCode = 'upload_folder_prepare_failed') {
  const code = String(error && error.code || fallbackCode)
  if (code === 'auth_session_changed') return { code, reason: 'auth session changed' }
  if (code === 'upload_sender_destroyed') return { code, reason: 'upload window closed' }
  if (code === 'request_aborted') return { code, reason: 'upload folder preparation stopped' }
  if (code === 'not_signed_in') return { code, reason: 'not signed in' }
  return { code, reason: 'upload folder preparation failed' }
}

class UploadSelectionCoordinator {
  constructor(options = {}) {
    this.dialog = options.dialog || null
    this.fs = options.fs || fs.promises
    this.path = options.path || path
    this.auth = options.auth || null
    this.client = options.client || null
    this.transferManager = options.transferManager || null
    this.markSearchStale = typeof options.markSearchStale === 'function' ? options.markSearchStale : () => {}
    this.limits = boundedLimits(options.limits)
    this.inFlight = new WeakSet()
    this.resolveUploadConflict = typeof options.resolveUploadConflict === 'function' ? options.resolveUploadConflict : null
  }

  async queue(kind, parentIdValue, context = {}) {
    const summary = createUploadSummary(kind)
    if (kind !== 'files' && kind !== 'folder') {
      return errorResult('upload_kind_invalid', 'upload kind is invalid', summary)
    }
    const parentId = validParentId(parentIdValue)
    if (parentId === null) {
      return errorResult('upload_parent_invalid', 'upload destination is invalid', summary)
    }
    const sender = context.sender
    if (!sender || (typeof sender !== 'object' && typeof sender !== 'function')) {
      return errorResult('upload_sender_invalid', 'upload window is unavailable', summary)
    }
    if (!this._isSignedIn()) {
      return errorResult('not_signed_in', 'not signed in', summary)
    }
    if (!this.dialog || typeof this.dialog.showOpenDialog !== 'function') {
      return errorResult('upload_picker_unavailable', 'upload picker is unavailable', summary)
    }
    if (this.inFlight.has(sender)) {
      return errorResult('upload_selection_busy', 'upload selection already in progress', summary)
    }

    const expectedAuthEpoch = this.auth.authEpoch
    this.inFlight.add(sender)
    try {
      this._assertActive(expectedAuthEpoch, sender)
      let selection
      try {
        const options = {
          title: kind === 'files' ? '上传文件' : '上传文件夹',
          properties: kind === 'files' ? ['openFile', 'multiSelections'] : ['openDirectory'],
        }
        selection = context.parentWindow
          ? await this.dialog.showOpenDialog(context.parentWindow, options)
          : await this.dialog.showOpenDialog(options)
      } catch {
        return errorResult('upload_picker_failed', 'upload picker failed', summary)
      }

      const filePaths = selection && Array.isArray(selection.filePaths) ? selection.filePaths : []
      summary.selected = kind === 'folder' ? (filePaths.length ? 1 : 0) : filePaths.length
      if (!selection || selection.canceled || !filePaths.length) {
        summary.canceled = true
        return { ok: true, value: finalizeSummary(summary) }
      }

      try {
        this._assertActive(expectedAuthEpoch, sender)
      } catch (error) {
        summary.stopped = true
        const fatal = safeFatal(error)
        return errorResult(fatal.code, fatal.reason, summary)
      }

      if (kind === 'files') {
        return await this._queueFiles(filePaths, parentId, expectedAuthEpoch, sender, summary)
      }
      return await this._queueFolder(filePaths[0], parentId, expectedAuthEpoch, sender, summary)
    } finally {
      this.inFlight.delete(sender)
    }
  }

  async queuePaths(paths, parentIdValue, context = {}) {
    const summary = createUploadSummary('files')
    const parentId = validParentId(parentIdValue)
    if (parentId === null) return errorResult('upload_parent_invalid', 'upload destination is invalid', summary)
    if (!Array.isArray(paths) || paths.length === 0) return errorResult('upload_selection_empty', 'no files selected', summary)
    if (!this._isSignedIn()) return errorResult('not_signed_in', 'not signed in', summary)
    const sender = context.sender
    const expectedAuthEpoch = this.auth && Number.isFinite(this.auth.authEpoch) ? this.auth.authEpoch : undefined
    try {
      this._assertActive(expectedAuthEpoch, sender)
    } catch (error) {
      const fatal = safeFatal(error)
      return errorResult(fatal.code, fatal.reason, summary)
    }
    return this._queueFiles(paths, parentId, expectedAuthEpoch, sender, summary)
  }

  _isSignedIn() {
    if (!this.auth) return false
    if (typeof this.auth.hasValidAccessToken === 'function' && this.auth.hasValidAccessToken()) return true
    return !!(this.auth.tokens && typeof this.auth.isRefreshExpired === 'function' && !this.auth.isRefreshExpired())
  }

  _assertActive(expectedAuthEpoch, sender) {
    if (sender && typeof sender.isDestroyed === 'function' && sender.isDestroyed()) {
      throw new UploadSelectionError('upload window closed', 'upload_sender_destroyed')
    }
    if (!this.auth || this.auth.authEpoch !== expectedAuthEpoch) {
      throw new UploadSelectionError('auth session changed', 'auth_session_changed')
    }
  }

  async _queueFiles(filePaths, parentId, expectedAuthEpoch, sender, summary) {
    let files
    try {
      files = await this._discoverSelectedFiles(filePaths)
    } catch (error) {
      const code = error && error.code || 'upload_discovery_failed'
      const reason = code === 'upload_discovery_limit'
        ? 'upload selection exceeds the supported limit'
        : 'upload files could not be read'
      return errorResult(code, reason, summary)
    }
    summary.discoveredFiles = files.accepted.length
    summary.skippedEntries = files.skippedEntries

    const existingNames = await this._existingNames(parentId, expectedAuthEpoch)
    for (let index = 0; index < files.accepted.length; index += 1) {
      try {
        this._assertActive(expectedAuthEpoch, sender)
      } catch (error) {
        summary.stopped = true
        summary.unattemptedFiles += files.accepted.length - index
        const fatal = safeFatal(error)
        return errorResult(fatal.code, fatal.reason, summary)
      }
      try {
        const originalName = this.path.basename(files.accepted[index])
        let decision = 'keepBoth'
        if (this.resolveUploadConflict) decision = await this.resolveUploadConflict(originalName, existingNames)
        else if (this.dialog && typeof this.dialog.showMessageBox === 'function' && existingNames.has(originalName.toLowerCase())) {
          const answer = await this.dialog.showMessageBox({
            type: 'question',
            title: '上传文件名冲突',
            message: `云盘中已存在“${originalName}”`,
            buttons: ['保留两者', '跳过', '取消上传'],
            defaultId: 0,
            cancelId: 2,
          })
          decision = Number(answer && answer.response) === 1 ? 'skip' : Number(answer && answer.response) === 2 ? 'cancel' : 'keepBoth'
        }
        const selected = chooseRemoteName(originalName, existingNames, decision)
        if (selected.action === 'skip') { summary.skippedEntries += 1; continue }
        existingNames.add(selected.remoteName.toLowerCase())
        const id = this.transferManager && this.transferManager.uploadFile(
          files.accepted[index],
          parentId,
          { expectedAuthEpoch, remoteName: selected.remoteName }
        )
        if (id) summary.queuedFiles += 1
        else summary.failedFiles += 1
      } catch (error) {
        if (error && error.code === 'upload_name_conflict_canceled') {
          summary.stopped = true
          summary.unattemptedFiles += files.accepted.length - index - 1
          return errorResult(error.code, 'upload canceled by name conflict', summary)
        }
        if (error && (error.code === 'auth_session_changed' || error.code === 'upload_sender_destroyed')) {
          summary.stopped = true
          summary.unattemptedFiles += files.accepted.length - index
          const fatal = safeFatal(error)
          return errorResult(fatal.code, fatal.reason, summary)
        }
        summary.failedFiles += 1
      }
    }
    return { ok: true, value: finalizeSummary(summary) }
  }

  async _existingNames(parentId, expectedAuthEpoch) {
    const names = new Set()
    if (!this.client || typeof this.client.listFiles !== 'function') return names
    try {
      let token = ''
      do {
        const page = await this.client.listFiles(parentId, token, { expectedAuthEpoch })
        for (const file of (page && page.files) || []) if (file && file.name) names.add(String(file.name).toLowerCase())
        token = String(page && page.nextPageToken || '')
      } while (token)
    } catch {}
    return names
  }

  async _discoverSelectedFiles(filePaths) {
    if (filePaths.length > this.limits.maxNodes) {
      throw new UploadSelectionError('selection limit exceeded', 'upload_discovery_limit')
    }
    const accepted = []
    const seen = new Set()
    let skippedEntries = 0
    for (const rawPath of filePaths) {
      const text = String(rawPath || '')
      if (!text) {
        skippedEntries += 1
        continue
      }
      const filePath = this.path.resolve(text)
      const key = filePath.toLowerCase()
      if (seen.has(key)) {
        skippedEntries += 1
        continue
      }
      seen.add(key)
      let stat
      try {
        stat = await this.fs.lstat(filePath)
      } catch {
        skippedEntries += 1
        continue
      }
      if (!stat || typeof stat.isFile !== 'function' || !stat.isFile() ||
          typeof stat.isSymbolicLink === 'function' && stat.isSymbolicLink()) {
        skippedEntries += 1
        continue
      }
      accepted.push(filePath)
      if (accepted.length > this.limits.maxFiles) {
        throw new UploadSelectionError('file limit exceeded', 'upload_discovery_limit')
      }
    }
    return { accepted, skippedEntries }
  }

  async _queueFolder(rootValue, parentId, expectedAuthEpoch, sender, summary) {
    let discovery
    try {
      discovery = await this._discoverFolder(rootValue)
    } catch (error) {
      const code = error && error.code || 'upload_discovery_failed'
      const reason = code === 'upload_discovery_limit'
        ? 'upload selection exceeds the supported limit'
        : 'upload folder could not be read'
      return errorResult(code, reason, summary)
    }
    summary.discoveredFiles = discovery.files.length
    summary.discoveredFolders = discovery.directories.length
    summary.skippedEntries = discovery.skippedEntries

    const cloudIds = new Map()
    let indexInvalidated = false
    const invalidateCreatedFolders = () => {
      if (indexInvalidated || summary.createdFolders <= 0) return
      indexInvalidated = true
      try { this.markSearchStale() } catch {}
    }

    for (let index = 0; index < discovery.directories.length; index += 1) {
      const directory = discovery.directories[index]
      const cloudParentId = directory.parentPath === null ? parentId : cloudIds.get(directory.parentPath)
      if (directory.parentPath !== null && !cloudParentId) {
        summary.unattemptedFolders += 1
        continue
      }
      try {
        this._assertActive(expectedAuthEpoch, sender)
      } catch (error) {
        summary.stopped = true
        summary.unattemptedFolders += discovery.directories.length - index
        summary.unattemptedFiles = discovery.files.length
        invalidateCreatedFolders()
        const fatal = safeFatal(error)
        return errorResult(fatal.code, fatal.reason, summary)
      }

      let created
      try {
        created = await this.client.createFolder(directory.name, cloudParentId, { expectedAuthEpoch })
      } catch (error) {
        summary.failedFolders += 1
        if (isItemRejection(error)) continue
        summary.stopped = true
        summary.unattemptedFolders += discovery.directories.length - index - 1
        summary.unattemptedFiles = discovery.files.length
        invalidateCreatedFolders()
        const fatal = safeFatal(error)
        return errorResult(fatal.code, fatal.reason, summary)
      }
      const createdId = String(created && created.id || '').trim()
      if (!createdId || createdId.length > 1024 || /[\x00-\x1f\x7f]/.test(createdId)) {
        summary.failedFolders += 1
        summary.stopped = true
        summary.unattemptedFolders += discovery.directories.length - index - 1
        summary.unattemptedFiles = discovery.files.length
        invalidateCreatedFolders()
        return errorResult('mkdir_response_malformed', 'upload folder preparation failed', summary)
      }
      cloudIds.set(directory.path, createdId)
      summary.createdFolders += 1
      try {
        this._assertActive(expectedAuthEpoch, sender)
      } catch (error) {
        summary.stopped = true
        summary.unattemptedFolders += discovery.directories.length - index - 1
        summary.unattemptedFiles = discovery.files.length
        invalidateCreatedFolders()
        const fatal = safeFatal(error)
        return errorResult(fatal.code, fatal.reason, summary)
      }
    }
    invalidateCreatedFolders()

    const folderNames = new Map()
    for (let index = 0; index < discovery.files.length; index += 1) {
      const file = discovery.files[index]
      const cloudParentId = cloudIds.get(file.parentPath)
      if (!cloudParentId) {
        summary.unattemptedFiles += 1
        continue
      }
      try {
        this._assertActive(expectedAuthEpoch, sender)
      } catch (error) {
        summary.stopped = true
        summary.unattemptedFiles += discovery.files.length - index
        const fatal = safeFatal(error)
        return errorResult(fatal.code, fatal.reason, summary)
      }
      try {
        if (!folderNames.has(cloudParentId)) folderNames.set(cloudParentId, await this._existingNames(cloudParentId, expectedAuthEpoch))
        const names = folderNames.get(cloudParentId)
        const originalName = this.path.basename(file.path)
        let decision = 'keepBoth'
        if (this.resolveUploadConflict) decision = await this.resolveUploadConflict(originalName, names)
        else if (this.dialog && typeof this.dialog.showMessageBox === 'function' && names.has(originalName.toLowerCase())) {
          const answer = await this.dialog.showMessageBox({ type: 'question', title: '上传文件名冲突', message: `云盘中已存在“${originalName}”`, buttons: ['保留两者', '跳过', '取消上传'], defaultId: 0, cancelId: 2 })
          decision = Number(answer && answer.response) === 1 ? 'skip' : Number(answer && answer.response) === 2 ? 'cancel' : 'keepBoth'
        }
        const selected = chooseRemoteName(originalName, names, decision)
        if (selected.action === 'skip') { summary.skippedEntries += 1; continue }
        names.add(selected.remoteName.toLowerCase())
        const id = this.transferManager && this.transferManager.uploadFile(
          file.path,
          cloudParentId,
          { expectedAuthEpoch, remoteName: selected.remoteName }
        )
        if (id) summary.queuedFiles += 1
        else summary.failedFiles += 1
      } catch (error) {
        if (error && error.code === 'upload_name_conflict_canceled') {
          summary.stopped = true
          summary.unattemptedFiles += discovery.files.length - index - 1
          return errorResult(error.code, 'upload canceled by name conflict', summary)
        }
        if (error && (error.code === 'auth_session_changed' || error.code === 'upload_sender_destroyed')) {
          summary.stopped = true
          summary.unattemptedFiles += discovery.files.length - index
          const fatal = safeFatal(error)
          return errorResult(fatal.code, fatal.reason, summary)
        }
        summary.failedFiles += 1
      }
    }
    return { ok: true, value: finalizeSummary(summary) }
  }

  async _discoverFolder(rootValue) {
    const rootText = String(rootValue || '')
    if (!rootText) {
      throw new UploadSelectionError('root unavailable', 'upload_discovery_failed')
    }
    const rootPath = this.path.resolve(rootText)
    let rootStat
    try {
      rootStat = await this.fs.lstat(rootPath)
    } catch {
      throw new UploadSelectionError('root unavailable', 'upload_discovery_failed')
    }
    if (!rootStat || typeof rootStat.isDirectory !== 'function' || !rootStat.isDirectory() ||
        typeof rootStat.isSymbolicLink === 'function' && rootStat.isSymbolicLink()) {
      throw new UploadSelectionError('root is not a directory', 'upload_discovery_failed')
    }

    const directories = []
    const files = []
    let nodes = 1
    let skippedEntries = 0
    const walk = async (directoryPath, parentPath, depth, root) => {
      let entries
      try {
        entries = await this.fs.readdir(directoryPath, { withFileTypes: true })
      } catch {
        if (root) throw new UploadSelectionError('root unreadable', 'upload_discovery_failed')
        skippedEntries += 1
        return
      }
      const name = this.path.basename(directoryPath) || this.path.parse(directoryPath).name || 'folder'
      directories.push({ path: directoryPath, parentPath, name, depth })
      for (const entry of Array.from(entries || []).sort(compareEntryNames)) {
        nodes += 1
        if (nodes > this.limits.maxNodes) {
          throw new UploadSelectionError('node limit exceeded', 'upload_discovery_limit')
        }
        const childDepth = depth + 1
        if (childDepth > this.limits.maxDepth) {
          throw new UploadSelectionError('depth limit exceeded', 'upload_discovery_limit')
        }
        const childPath = this.path.join(directoryPath, String(entry && entry.name || ''))
        let stat
        try {
          stat = await this.fs.lstat(childPath)
        } catch {
          skippedEntries += 1
          continue
        }
        if (!stat || typeof stat.isSymbolicLink === 'function' && stat.isSymbolicLink()) {
          skippedEntries += 1
          continue
        }
        if (typeof stat.isDirectory === 'function' && stat.isDirectory()) {
          await walk(childPath, directoryPath, childDepth, false)
          continue
        }
        if (typeof stat.isFile === 'function' && stat.isFile()) {
          files.push({ path: childPath, parentPath: directoryPath, depth: childDepth })
          if (files.length > this.limits.maxFiles) {
            throw new UploadSelectionError('file limit exceeded', 'upload_discovery_limit')
          }
          continue
        }
        skippedEntries += 1
      }
    }
    await walk(rootPath, null, 0, true)
    return { directories, files, skippedEntries }
  }
}

module.exports = {
  UploadSelectionCoordinator,
  UploadSelectionError,
  createUploadSummary,
  finalizeSummary,
  validParentId,
  DEFAULT_LIMITS,
}
