'use strict'

const fs = require('node:fs')
const path = require('node:path')
const { generateDeviceId } = require('./device-id')
const { appDataRoot } = require('./app-data')
const { normalizeDownloadConcurrency } = require('../transfers/transfer-policy')

const DEFAULT_PREFERENCES = {
  theme: 'dark',
  language: 'zh-CN',
  autoStart: false,
  startupPage: 'files',
  minimizeToTray: true,
  downloadConcurrency: 3,
  notifyDownloadComplete: true,
  notifyDownloadFail: true,
  notifyUploadComplete: true,
  notifyUploadFail: true,
  notifyCloudComplete: true,
  notifyCloudFail: true,
  askDownloadPath: true,
  downloadSpeedLimit: 'none',
  downloadLimitOnWifiOnly: false,
  defaultQuality: '1080p',
  defaultSubtitle: 'zh-CN',
  autoPlayNext: true,
  hardwareAcceleration: true,
  clipboardMagnetDetect: true,
  preventSleepDuringTransfer: false,
  separateAppFolders: false,
  btSubfolderFilter: 'off',
  playerWindowSize: 'default',
  magnetHandler: false,
}

const PREFERENCE_TYPES = {
  theme: 'string',
  language: 'string',
  autoStart: 'boolean',
  startupPage: 'string',
  minimizeToTray: 'boolean',
  downloadConcurrency: 'number',
  notifyDownloadComplete: 'boolean',
  notifyDownloadFail: 'boolean',
  notifyUploadComplete: 'boolean',
  notifyUploadFail: 'boolean',
  notifyCloudComplete: 'boolean',
  notifyCloudFail: 'boolean',
  askDownloadPath: 'boolean',
  downloadSpeedLimit: 'string',
  downloadLimitOnWifiOnly: 'boolean',
  defaultQuality: 'string',
  defaultSubtitle: 'string',
  autoPlayNext: 'boolean',
  hardwareAcceleration: 'boolean',
  clipboardMagnetDetect: 'boolean',
  preventSleepDuringTransfer: 'boolean',
  separateAppFolders: 'boolean',
  btSubfolderFilter: 'string',
  playerWindowSize: 'string',
  magnetHandler: 'boolean',
}

const PREFERENCE_VALUES = {
  theme: new Set(['dark', 'light', 'system']),
  startupPage: new Set(['files', 'recent', 'trash', 'shares', 'downloads', 'history', 'starred']),
  btSubfolderFilter: new Set(['off', 'smart']),
  playerWindowSize: new Set(['default', 'small', 'large']),
}
const LEGACY_NOTIFICATION_KEY = 'downloadCompleteNotification'

class SettingsStore {
  constructor(filePath) {
    this._filePath = filePath || path.join(appDataRoot(), 'settings.json')
  }

  deviceId() {
    const data = this._read()
    if (!data.deviceId) {
      data.deviceId = generateDeviceId()
      this._write(data)
    }
    return data.deviceId
  }

  setDeviceId(value) {
    const id = String(value || '').trim()
    if (!id) return
    const data = this._read()
    data.deviceId = id
    this._write(data)
  }

  downloadPath() {
    const data = this._read()
    return data.downloadPath || ''
  }

  setDownloadPath(value) {
    const data = this._read()
    data.downloadPath = value || ''
    this._write(data)
  }

  preferences() {
    const data = this._read()
    return normalizePreferences(migratePreferences(data.preferences))
  }

  setPreference(key, value) {
    const name = String(key || '')
    if (!Object.prototype.hasOwnProperty.call(PREFERENCE_TYPES, name)) {
      throw new Error(`unknown setting: ${name}`)
    }
    const data = this._read()
    const current = normalizePreferences(migratePreferences(data.preferences))
    current[name] = normalizePreferenceValue(name, value)
    data.preferences = current
    this._write(data)
    return this.preferences()
  }

  setPreferences(patch) {
    const updates = patch && typeof patch === 'object' ? patch : {}
    const data = this._read()
    const current = normalizePreferences(migratePreferences(data.preferences))
    for (const [key, value] of Object.entries(updates)) {
      if (!Object.prototype.hasOwnProperty.call(PREFERENCE_TYPES, key)) {
        throw new Error(`unknown setting: ${key}`)
      }
      current[key] = normalizePreferenceValue(key, value)
    }
    data.preferences = current
    this._write(data)
    return this.preferences()
  }

  _read() {
    try {
      const raw = fs.readFileSync(this._filePath, 'utf8')
      const data = JSON.parse(raw)
      return data && typeof data === 'object' ? data : {}
    } catch {
      return {}
    }
  }

  _write(data) {
    fs.mkdirSync(path.dirname(this._filePath), { recursive: true })
    fs.writeFileSync(this._filePath, JSON.stringify(canonicalData(data), null, 2), 'utf8')
  }
}

function migratePreferences(value) {
  const saved = value && typeof value === 'object' && !Array.isArray(value) ? { ...value } : {}
  if (!Object.prototype.hasOwnProperty.call(saved, 'notifyDownloadComplete') &&
      Object.prototype.hasOwnProperty.call(saved, LEGACY_NOTIFICATION_KEY)) {
    saved.notifyDownloadComplete = saved[LEGACY_NOTIFICATION_KEY]
  }
  delete saved[LEGACY_NOTIFICATION_KEY]
  return saved
}

function canonicalData(data) {
  const source = data && typeof data === 'object' && !Array.isArray(data) ? data : {}
  const out = {
    preferences: normalizePreferences(migratePreferences(source.preferences)),
  }
  const deviceId = String(source.deviceId || '').trim()
  const downloadPath = String(source.downloadPath || '')
  if (deviceId) out.deviceId = deviceId
  if (downloadPath) out.downloadPath = downloadPath
  return out
}

function normalizePreferences(saved) {
  const out = { ...DEFAULT_PREFERENCES }
  for (const key of Object.keys(DEFAULT_PREFERENCES)) {
    if (Object.prototype.hasOwnProperty.call(saved, key)) {
      out[key] = normalizePreferenceValue(key, saved[key])
    }
  }
  return out
}

function normalizePreferenceValue(key, value) {
  const type = PREFERENCE_TYPES[key]
  if (type === 'boolean') return !!value
  if (type === 'number') {
    if (key === 'downloadConcurrency') return normalizeDownloadConcurrency(value)
    const n = Number(value)
    return Number.isFinite(n) ? Math.trunc(n) : DEFAULT_PREFERENCES[key]
  }
  const text = String(value == null ? '' : value) || DEFAULT_PREFERENCES[key]
  const allowed = PREFERENCE_VALUES[key]
  return allowed && !allowed.has(text) ? DEFAULT_PREFERENCES[key] : text
}

module.exports = { SettingsStore, DEFAULT_PREFERENCES }
