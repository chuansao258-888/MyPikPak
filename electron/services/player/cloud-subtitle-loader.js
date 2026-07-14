'use strict'

const fs = require('node:fs')
const os = require('node:os')
const path = require('node:path')
const crypto = require('node:crypto')

const SUPPORTED_EXTENSIONS = new Set(['.srt', '.ass', '.ssa', '.vtt'])
const DEFAULT_MAX_BYTES = 8 * 1024 * 1024
const DEFAULT_TIMEOUT_MS = 30_000

function cloudSubtitleError(message, code) {
  const error = new Error(message)
  error.code = code
  return error
}

function normalizeCloudSubtitleFile(fileId, name) {
  const subtitleFileId = typeof fileId === 'string' ? fileId.trim() : ''
  const subtitleName = typeof name === 'string' ? name.trim() : ''
  if (!subtitleFileId || subtitleFileId.length > 1024 || !subtitleName || subtitleName.length > 255) {
    throw cloudSubtitleError('cloud subtitle request is invalid', 'cloud_subtitle_request_invalid')
  }
  if (/[\u0000-\u001f\u007f/\\]/.test(subtitleName)) {
    throw cloudSubtitleError('cloud subtitle request is invalid', 'cloud_subtitle_request_invalid')
  }
  const extension = path.extname(subtitleName).toLowerCase()
  if (!SUPPORTED_EXTENSIONS.has(extension)) {
    throw cloudSubtitleError('unsupported subtitle format', 'cloud_subtitle_format_unsupported')
  }
  return { subtitleFileId, subtitleName, extension }
}

function validateCloudSubtitleRequest(fileId, name, mediaFileId) {
  const normalized = normalizeCloudSubtitleFile(fileId, name)
  const expectedMediaFileId = typeof mediaFileId === 'string' ? mediaFileId.trim() : ''
  if (!expectedMediaFileId || expectedMediaFileId.length > 1024) {
    throw cloudSubtitleError('cloud subtitle request is invalid', 'cloud_subtitle_request_invalid')
  }
  return { ...normalized, expectedMediaFileId }
}

class CloudSubtitleLoader {
  constructor(options = {}) {
    if (typeof options.resolveFileUrl !== 'function') {
      throw new Error('cloud subtitle resolver is required')
    }
    if (typeof options.fetch !== 'function') {
      throw new Error('cloud subtitle transport is required')
    }
    this._resolveFileUrl = options.resolveFileUrl
    this._fetch = options.fetch
    this._fs = options.fileSystem || fs
    this._fsp = this._fs.promises
    this._tempRoot = options.tempRoot || os.tmpdir()
    this._maxBytes = positiveInteger(options.maxBytes, DEFAULT_MAX_BYTES)
    this._timeoutMs = positiveInteger(options.timeoutMs, DEFAULT_TIMEOUT_MS)
    this._directory = ''
    this._directoryPromise = null
    this._owned = new Set()
    this._cleanupPending = new Set()
  }

  async download(fileId, name, options = {}) {
    const normalized = normalizeCloudSubtitleFile(fileId, name)
    const externalSignal = options.signal
    if (externalSignal && externalSignal.aborted) {
      throw cloudSubtitleError('cloud subtitle request was cancelled', 'cloud_subtitle_cancelled')
    }

    let resolved
    try {
      resolved = await this._resolveFileUrl(normalized.subtitleFileId)
    } catch {
      if (externalSignal && externalSignal.aborted) {
        throw cloudSubtitleError('cloud subtitle request was cancelled', 'cloud_subtitle_cancelled')
      }
      throw cloudSubtitleError('cloud subtitle could not be resolved', 'cloud_subtitle_resolve_failed')
    }
    if (externalSignal && externalSignal.aborted) {
      throw cloudSubtitleError('cloud subtitle request was cancelled', 'cloud_subtitle_cancelled')
    }

    let url
    try {
      url = new URL(String(resolved || ''))
    } catch {
      throw cloudSubtitleError('cloud subtitle URL is invalid', 'cloud_subtitle_url_invalid')
    }
    if (url.protocol !== 'https:') {
      throw cloudSubtitleError('cloud subtitle URL is invalid', 'cloud_subtitle_url_invalid')
    }

    const controller = new AbortController()
    let timedOut = false
    const abortFromCaller = () => controller.abort()
    if (externalSignal) externalSignal.addEventListener('abort', abortFromCaller, { once: true })
    const timer = setTimeout(() => {
      timedOut = true
      controller.abort()
    }, this._timeoutMs)

    try {
      let response
      try {
        response = await this._fetch(url.toString(), {
        method: 'GET',
        signal: controller.signal,
        redirect: 'error',
        credentials: 'omit',
        referrerPolicy: 'no-referrer',
        })
      } catch {
        if (timedOut) throw cloudSubtitleError('cloud subtitle download timed out', 'cloud_subtitle_timeout')
        if ((externalSignal && externalSignal.aborted) || controller.signal.aborted) {
          throw cloudSubtitleError('cloud subtitle request was cancelled', 'cloud_subtitle_cancelled')
        }
        throw cloudSubtitleError('cloud subtitle download failed', 'cloud_subtitle_download_failed')
      }

      const responseStatus = Number(response && response.status)
      if (!response || response.ok !== true || !Number.isInteger(responseStatus) || responseStatus < 200 || responseStatus >= 300) {
        throw cloudSubtitleError('cloud subtitle download failed', 'cloud_subtitle_http_failed')
      }
      const contentLength = headerValue(response.headers, 'content-length')
      if (contentLength !== null) {
        if (!/^\d+$/.test(contentLength)) {
          throw cloudSubtitleError('cloud subtitle response is invalid', 'cloud_subtitle_body_invalid')
        }
        if (Number(contentLength) > this._maxBytes) {
          throw cloudSubtitleError('cloud subtitle is too large', 'cloud_subtitle_too_large')
        }
      }
      if (!response.body || typeof response.body.getReader !== 'function') {
        throw cloudSubtitleError('cloud subtitle response is invalid', 'cloud_subtitle_body_invalid')
      }
      if (controller.signal.aborted) {
        if (timedOut) throw cloudSubtitleError('cloud subtitle download timed out', 'cloud_subtitle_timeout')
        throw cloudSubtitleError('cloud subtitle request was cancelled', 'cloud_subtitle_cancelled')
      }

      let directory
      try {
        directory = await this._ensureDirectory()
      } catch {
        throw cloudSubtitleError('cloud subtitle write failed', 'cloud_subtitle_write_failed')
      }
      const candidatePath = path.join(directory, `${crypto.randomBytes(16).toString('hex')}${normalized.extension}`)
      let handle = null
      let reader = null
      let failure = null
      let total = 0
      try {
        try {
          handle = await this._fsp.open(candidatePath, 'wx')
        } catch {
          throw cloudSubtitleError('cloud subtitle write failed', 'cloud_subtitle_write_failed')
        }
        this._owned.add(candidatePath)
        reader = response.body.getReader()
        while (true) {
          if (controller.signal.aborted) {
            if (timedOut) throw cloudSubtitleError('cloud subtitle download timed out', 'cloud_subtitle_timeout')
            throw cloudSubtitleError('cloud subtitle request was cancelled', 'cloud_subtitle_cancelled')
          }
          const chunk = await reader.read()
          if (!chunk || chunk.done) break
          const bytes = Buffer.from(chunk.value || [])
          total += bytes.byteLength
          if (total > this._maxBytes) {
            controller.abort()
            throw cloudSubtitleError('cloud subtitle is too large', 'cloud_subtitle_too_large')
          }
          if (bytes.byteLength) {
            try { await handle.write(bytes) } catch {
              throw cloudSubtitleError('cloud subtitle write failed', 'cloud_subtitle_write_failed')
            }
          }
        }
        if (!total) throw cloudSubtitleError('cloud subtitle response is empty', 'cloud_subtitle_body_invalid')
      } catch (error) {
        if (error && error.code && String(error.code).startsWith('cloud_subtitle_')) failure = error
        else if (timedOut) failure = cloudSubtitleError('cloud subtitle download timed out', 'cloud_subtitle_timeout')
        else if (externalSignal && externalSignal.aborted) {
          failure = cloudSubtitleError('cloud subtitle request was cancelled', 'cloud_subtitle_cancelled')
        } else failure = cloudSubtitleError('cloud subtitle download failed', 'cloud_subtitle_download_failed')
      } finally {
        if (failure && reader && typeof reader.cancel === 'function') {
          try { await reader.cancel() } catch {}
        }
        if (handle) {
          try { await handle.close() } catch {
            if (!failure) failure = cloudSubtitleError('cloud subtitle write failed', 'cloud_subtitle_write_failed')
          }
        }
      }

      if (failure) {
        this.release(candidatePath)
        throw failure
      }
      return { path: candidatePath, name: normalized.subtitleName }
    } finally {
      clearTimeout(timer)
      if (externalSignal) externalSignal.removeEventListener('abort', abortFromCaller)
    }
  }

  release(filePath) {
    if (!this._owned.has(filePath)) return true
    try {
      this._fs.rmSync(filePath, { force: true })
      this._owned.delete(filePath)
      this._cleanupPending.delete(filePath)
      this._removeEmptyDirectory()
      return true
    } catch {
      this._cleanupPending.add(filePath)
      return false
    }
  }

  retryCleanup() {
    for (const filePath of [...this._cleanupPending]) this.release(filePath)
    this._removeEmptyDirectory()
  }

  releaseAll() {
    for (const filePath of [...this._owned]) this.release(filePath)
    this.retryCleanup()
  }

  async _ensureDirectory() {
    if (this._directory) return this._directory
    if (!this._directoryPromise) {
      this._directoryPromise = this._fsp.mkdtemp(path.join(this._tempRoot, 'pikpak-cloud-subtitles-'))
        .then((directory) => {
          this._directory = directory
          return directory
        })
        .finally(() => { this._directoryPromise = null })
    }
    return this._directoryPromise
  }

  _removeEmptyDirectory() {
    if (!this._directory || this._owned.size || this._cleanupPending.size) return
    try {
      this._fs.rmdirSync(this._directory)
      this._directory = ''
    } catch {
      /* An empty directory can be retried after the next owned-file cleanup. */
    }
  }
}

function positiveInteger(value, fallback) {
  const number = Number(value)
  return Number.isInteger(number) && number > 0 ? number : fallback
}

function headerValue(headers, name) {
  if (!headers || typeof headers.get !== 'function') return null
  const value = headers.get(name)
  return value == null ? null : String(value).trim()
}

module.exports = {
  CloudSubtitleLoader,
  validateCloudSubtitleRequest,
  normalizeCloudSubtitleFile,
  DEFAULT_MAX_BYTES,
  DEFAULT_TIMEOUT_MS,
}
