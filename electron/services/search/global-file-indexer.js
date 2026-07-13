'use strict'

const { createHash } = require('node:crypto')
const { userIdFromAccessToken } = require('../api/auth-manager')

function indexError(message, code) {
  const error = new Error(message)
  error.code = code
  return error
}

function accountScopeFromAccessToken(accessToken) {
  const accountId = userIdFromAccessToken(accessToken)
  if (!accountId) return ''
  return createHash('sha256').update(accountId, 'utf8').digest('hex')
}

function abortError(code = 'index_cancelled') {
  return indexError('search index build cancelled', code)
}

function isAbort(error) {
  return !!error && (
    error.code === 'index_cancelled' ||
    error.code === 'index_page_timeout' ||
    error.code === 'request_aborted' ||
    error.name === 'AbortError'
  )
}

function retryDelaySeconds(error) {
  const raw = Number(error && error.retryAfterSeconds)
  if (!Number.isFinite(raw)) return 1
  return Math.max(1, Math.min(60, Math.ceil(raw)))
}

function defaultSleep(milliseconds, signal) {
  return new Promise((resolve, reject) => {
    if (signal && signal.aborted) return reject(abortError())
    const cleanup = () => {
      if (signal) signal.removeEventListener('abort', onAbort)
    }
    const timer = setTimeout(() => {
      cleanup()
      resolve()
    }, milliseconds)
    const onAbort = () => {
      clearTimeout(timer)
      cleanup()
      reject(abortError())
    }
    if (signal) signal.addEventListener('abort', onAbort, { once: true })
  })
}

class GlobalFileIndexer {
  constructor(options = {}) {
    if (!options.db) throw new Error('search index database is required')
    if (!options.client || typeof options.client.listFiles !== 'function') {
      throw new Error('search listFiles client is required')
    }
    this._db = options.db
    this._client = options.client
    this._auth = options.auth || null
    this._maxWorkers = Math.max(1, Math.min(2, Number(options.maxWorkers) || 2))
    this._pageTimeoutMs = Math.max(1, Number(options.pageTimeoutMs) || 30000)
    this._sleep = options.sleep || defaultSleep
    this._build = null
    this._scope = ''
  }

  accountScope() {
    const scope = accountScopeFromAccessToken(this._auth && this._auth.accessToken)
    if (!scope) throw indexError('not signed in', 'not_signed_in')
    return scope
  }

  async initialize() {
    const scope = this.accountScope()
    this._scope = scope
    this._db.recoverInterruptedSearch(scope)
    const status = this._db.searchStatus(scope)
    if (!status.hasCompleteIndex) return this.rebuild()
    return status
  }

  async sessionChanged() {
    const nextScope = accountScopeFromAccessToken(this._auth && this._auth.accessToken)
    const previousScope = this._scope
    if (nextScope && nextScope === previousScope) {
      const status = this._db.searchStatus(nextScope)
      if (!status.hasCompleteIndex && !this._build) this.rebuild().catch(() => {})
      return this._db.searchStatus(nextScope)
    }
    if (this._build) await this.cancel()
    if (previousScope) this._db.clearSearchScope(previousScope)
    this._scope = nextScope
    if (!nextScope) return { status: 'not_started', hasCompleteIndex: false }
    this._db.recoverInterruptedSearch(nextScope)
    const status = this._db.searchStatus(nextScope)
    if (!status.hasCompleteIndex) this.rebuild().catch(() => {})
    return this._db.searchStatus(nextScope)
  }

  status() {
    return this._db.searchStatus(this.accountScope())
  }

  query(keywords, limit, offset) {
    return this._db.querySearch(this.accountScope(), keywords, limit, offset)
  }

  recent(limit, offset) {
    return this._db.queryCollection(this.accountScope(), 'recent', limit, offset)
  }

  starred(limit, offset) {
    return this._db.queryCollection(this.accountScope(), 'starred', limit, offset)
  }

  patchStarred(fileId, starred) {
    return this._db.patchSearchStarred(this.accountScope(), fileId, starred)
  }

  markStale() {
    const scope = this.accountScope()
    const build = this._build
    if (build && build.scope === scope) {
      build.controller.abort()
      build.promise.then(
        () => this._db.markSearchStale(scope),
        () => this._db.markSearchStale(scope)
      ).catch(() => {})
      return true
    }
    return this._db.markSearchStale(scope)
  }

  rebuild() {
    const scope = this.accountScope()
    if (this._build) {
      if (this._build.scope === scope) return this._build.promise
      throw indexError('another account index build is in progress', 'index_build_in_progress')
    }
    this._scope = scope
    const generation = this._db.beginSearchGeneration(scope)
    const controller = new AbortController()
    const build = { scope, generation, controller, promise: null }
    build.promise = this._runBuild(build).finally(() => {
      if (this._build === build) this._build = null
    })
    this._build = build
    return build.promise
  }

  async cancel(options = {}) {
    const build = this._build
    if (!build) return { cancelled: false }
    build.controller.abort()
    try {
      await build.promise
    } catch {
      // The build promise records the cancelled generation before settling.
    }
    if (options.clearScope) this._db.clearSearchScope(build.scope)
    return { cancelled: true }
  }

  async clearCurrentAccount() {
    const scope = this._scope || accountScopeFromAccessToken(this._auth && this._auth.accessToken)
    await this.cancel()
    if (scope) this._db.clearSearchScope(scope)
    this._scope = ''
    return { cleared: !!scope }
  }

  async _runBuild(build) {
    let indexedFileCount = 0
    let discoveredFolderCount = 1
    const visitedFolders = new Set([''])
    try {
      let level = ['']
      while (level.length) {
        if (build.controller.signal.aborted) throw abortError()
        const nextLevel = []
        let cursor = 0
        const worker = async () => {
          try {
            while (true) {
              if (build.controller.signal.aborted) throw abortError()
              const index = cursor
              cursor += 1
              if (index >= level.length) return
              const result = await this._indexFolder(build, level[index])
              indexedFileCount += result.indexedCount
              for (const folderId of result.folderIds) {
                if (visitedFolders.has(folderId)) continue
                visitedFolders.add(folderId)
                nextLevel.push(folderId)
                discoveredFolderCount += 1
              }
              this._db.updateSearchProgress(build.scope, build.generation, {
                discoveredFolderCount,
                indexedFileCount,
              })
            }
          } catch (error) {
            if (!build.controller.signal.aborted) {
              build.failure = error
              build.controller.abort()
            }
            throw error
          }
        }
        const workerCount = Math.min(this._maxWorkers, level.length)
        const settled = await Promise.allSettled(Array.from({ length: workerCount }, () => worker()))
        const rejected = settled.find((result) => result.status === 'rejected')
        if (rejected) throw build.failure || rejected.reason
        level = nextLevel
      }
      return this._db.completeSearchGeneration(build.scope, build.generation)
    } catch (error) {
      const cancelled = build.controller.signal.aborted && !build.failure &&
        (!error || error.code !== 'index_page_timeout')
      const status = cancelled ? 'cancelled' : 'failed'
      const code = cancelled ? 'index_cancelled' : (error && error.code || 'index_build_failed')
      this._db.abandonSearchGeneration(build.scope, build.generation, status, code)
      throw error
    }
  }

  async _indexFolder(build, parentId) {
    const folderIds = []
    const seenPageTokens = new Set()
    let indexedCount = 0
    let pageToken = ''
    do {
      if (seenPageTokens.has(pageToken)) {
        throw indexError('file list pagination repeated a page token', 'index_page_token_cycle')
      }
      seenPageTokens.add(pageToken)
      const page = await this._loadPage(build, parentId, pageToken)
      if (!page || page.ok === false || !Array.isArray(page.files)) {
        throw indexError('file list response is malformed', 'index_page_malformed')
      }
      indexedCount += this._db.appendSearchFiles(
        build.scope,
        build.generation,
        parentId,
        page.files
      )
      for (const file of page.files) {
        if (file && file.id && file.kind === 'drive#folder') folderIds.push(String(file.id))
      }
      pageToken = String(page.nextPageToken || '')
    } while (pageToken)
    return { folderIds, indexedCount }
  }

  async _loadPage(build, parentId, pageToken) {
    let retries = 0
    while (true) {
      if (build.controller.signal.aborted) throw abortError()
      try {
        return await this._withPageTimeout(
          build.controller.signal,
          (signal) => this._client.listFiles(parentId, pageToken, { signal })
        )
      } catch (error) {
        if (build.controller.signal.aborted) throw abortError()
        if (error && error.status === 429 && retries < 3) {
          retries += 1
          await this._sleep(retryDelaySeconds(error) * 1000, build.controller.signal)
          continue
        }
        throw error
      }
    }
  }

  _withPageTimeout(buildSignal, request) {
    const controller = new AbortController()
    let timedOut = false
    const onBuildAbort = () => controller.abort()
    buildSignal.addEventListener('abort', onBuildAbort, { once: true })
    const timer = setTimeout(() => {
      timedOut = true
      controller.abort()
    }, this._pageTimeoutMs)
    return Promise.resolve()
      .then(() => request(controller.signal))
      .catch((error) => {
        if (timedOut) throw indexError('search index page timed out', 'index_page_timeout')
        if (buildSignal.aborted || isAbort(error)) throw abortError()
        throw error
      })
      .finally(() => {
        clearTimeout(timer)
        buildSignal.removeEventListener('abort', onBuildAbort)
      })
  }
}

module.exports = {
  GlobalFileIndexer,
  accountScopeFromAccessToken,
  retryDelaySeconds,
}
